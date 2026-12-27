//! The `batten.toml` loader (house-style §8).
//!
//! Configuration is **one committed authority** — the repo `batten.toml` — plus
//! raise-only overrides (env, flags, a git-ignored `batten.local.toml`). This
//! module loads and validates *one file*; [`crate::resolve`] layers the files
//! and the overrides in the §8 precedence order and applies the raise-only
//! clamp (the standalone config-lint predicate over that clamp is CLOUD-87).
//!
//! The surface is deliberately narrow (non-negotiable rule 6): the config is a
//! typed struct with **no unknown keys** — a typo is an error, not a silently
//! ignored setting — and a required schema `version` so an incompatible file
//! fails loudly rather than being half-understood.
//!
//! ## Absence is the default layer; invalidity is still a refusal (CLOUD-70)
//!
//! A repository with **no** `batten.toml` resolves to [`defaults`] — §8's layer
//! 0, the one [`crate::resolve::Source::Default`] already models — rather than
//! failing, so `check` works out of the box and `init` is opt-in.
//!
//! That is emphatically **not** a widening of where configuration may come from
//! (non-negotiable rule 6): there is still one committed authority, still no
//! upward walk and no `conf.d` merge. Nothing new is *discovered*; a compiled-in
//! value is used when nothing was written. The two cases stay sharply apart —
//! **absence selects the defaults, invalidity never does.** A `batten.toml` that
//! is present and malformed, carries an unknown key, or declares an unsupported
//! `version` is refused exactly as before.
//!
//! [`load`] keeps the strict reading, and [`load_authority`] carries the
//! defaulting one, because absence means different things to different callers:
//! [`crate::trust`]'s comparand needs "this authority grants nothing" (deleting
//! the file is the *maximal weakening*, CLOUD-243) and [`crate::doctor`] needs to
//! report `config-missing`. Only the §8 resolution chain wants defaults.
//!
//! ## WHICH repository supplies the authority is separable from WHERE the run is
//!
//! [`authority_site`] is that separation and the whole of CLOUD-1228. A compiled
//! verb resolves its committed config from the working directory, where the
//! governed shell program it replaces resolved everything from `$0` and carried
//! its grammar inline — so 50 of 144 `tests/*.bats` suites, which `git init` a
//! throwaway repo to keep receipt writes off the real checkout (CLOUD-512), also
//! removed the config every successor needs. The sandbox is right and stays; what
//! was missing is a way to say the config lives elsewhere.
//!
//! **It does not widen §8.** One authority is read, never two; there is no merge,
//! no fallback to a built-in grammar and no directory walk. A named directory
//! with no `batten.toml` is could-not-look, for exactly `--config-from`'s reason.

use crate::attribution::AttributionExt as _;
use crate::census::ShellCensusExt as _;
use crate::commit::CommitExt as _;
use crate::prune::PruneExt as _;
#[cfg(test)]
use crate::rules::RuleExt as _;
#[cfg(test)]
use crate::rules::RuleKindExt as _;
use crate::sbom::DeclaredExt as _;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config_model::Rule;
use crate::error::Native;
use crate::error::UsageError;

use crate::config_model::CONFIG_FILE;
use crate::config_model::Config;
#[cfg(test)]
use crate::config_model::Perf;
#[cfg(test)]
use crate::config_model::PerfLatency;
use crate::config_model::SCHEMA_PATH;
use crate::config_model::SUPPORTED_VERSION;
use crate::config_model::Strictness;
use crate::config_model::Unit;
use crate::config_model::Unresolvable;

/// Parse and validate a `batten.toml` from `text`, attributing errors to
/// `source` (a path or label) in their messages.
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) for a malformed file, an unknown key,
/// or an unsupported [`Config::version`]. These are bad *input*, not internal
/// failures.
pub fn parse(cache: &ParseCache, text: &str, source: &str) -> Result<Config> {
    parse_shared(cache, text, source).map(std::sync::Arc::unwrap_or_clone)
}

/// [`parse`], sharing the remembered parse rather than cloning it out: for a
/// caller that only reads the `Config`.
///
/// # Errors
///
/// As [`parse`].
pub fn parse_shared(
    cache: &ParseCache,
    text: &str,
    source: &str,
) -> Result<std::sync::Arc<Config>> {
    // THE PIN BEFORE THE PARSE (CLOUD-2061): a stale engine is named before a key
    // it cannot read gets the chance to fail the parse, so the refusal says which
    // engine to install rather than which field was unknown.
    crate::engine::check(&cache.env(), text, source, crate::engine::running_stamp)?;
    let config = parse_remembered(cache, text, source)?;
    check_min_version(cache, &config, source)?;
    // NO FORGE WRITE HERE (CLOUD-2904): a load once declared the `[forge]` row
    // into a process-wide slot, which kept the first run's credential for every
    // run after it. The run reads its own row at its start
    // ([`declared_forge`], from `run`), onto the run's `rest::Fixture`, which
    // covers a verb that loads no config too (`land lap`, CLOUD-1622).
    Ok(config)
}

/// Declare this process's forge credential names from `dir`'s committed config,
/// before any verb dispatches.
///
/// **The writer for a verb that reads the forge without loading policy**
/// (CLOUD-1622). [`parse`] covers every path that loads a config, which is most
/// of them and is not all of them: `land lap` looks its pull request up through
/// the REST tier and never parses `batten.toml`, so on that path the declaration
/// had no writer at all, [`crate::rest::credential`] answered `None`, and the
/// request left unauthenticated. The forge then answers `403` and the lander
/// reports that its pull requests could not be read — a refusal that looks
/// exactly like a missing permission and is in fact a credential this consumer
/// holds and nobody named. Calling it once here makes the process, not the verb,
/// the unit the declaration is scoped to.
///
/// **Best-effort on purpose, and silent by design.** A tree with no config, or
/// one that will not parse, is not this function's business to report: every verb
/// that needs a config load reports that failure itself, with the span and the
/// remedy, and a second complaint here would be the same finding twice through a
/// channel that cannot carry a fix. Ungated for the same reason — a version floor
/// or a min-version refusal is a policy verdict, and reading a credential name is
/// not the place to reach one. Where nothing is declared, the REST tier keeps its
/// could-not-look rather than falling back to a spelling it guessed.
///
/// **THE `[forge]` TABLE ALONE, NEVER THE WHOLE LOAD** (CLOUD-2095). This runs
/// in every invocation's prologue, and it used to run [`parse_ungated`] — the
/// full `Config` deserialize and every load-time validator over the whole
/// authority — to keep two keys, before the verb parsed the same bytes again.
/// The outer shape here is lenient so no row is built; [`crate::rest::Forge`]
/// stays strict, so a `[forge]` key this build predates declares nothing rather
/// than half a table.
///
/// **THE RUN'S ROW, NEVER THE PROCESS'S** (CLOUD-2904): returned for the run's
/// own [`crate::rest::Fixture`], so a second run in one process reads its own
/// authority's `[forge]`, never the first's.
#[must_use]
pub fn declared_forge(cache: &ParseCache, dir: &Path) -> Option<crate::rest::Forge> {
    #[cfg(test)]
    cache
        .state
        .declares
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(CONFIG_FILE);
    // THE FORGE SLICE FIRST, WHEN IT IS CACHED FOR THESE BYTES (CLOUD-2904).
    // Only a full parse writes the parse cache, and `exec` never makes one, so
    // every `exec` sliced the 1.1 MB authority again: 20.0M of `exec -- true`'s
    // 24.4M instructions. And AHEAD of the warm parse: where that entry exists
    // it decodes the whole `Config` to read one table, 6.1M of the 14.2M left.
    // A verb that needs the rest decodes it itself, at the cost it always paid.
    let named = canonical_source(cache, &path.to_string_lossy());
    if let Some(slice) = cached_forge_slice(cache, &path, &named) {
        return forge_of_slice(&slice);
    }
    // THE PARSE OF EXACTLY THESE BYTES, WITHOUT READING THEM, where the stamp
    // names them (2026-11-16): the read was most of this prologue's cost.
    if let Some(config) = warm_config(cache, &path, &path.to_string_lossy()) {
        // ONCE PER AUTHORITY: the slice the next call answers from, so a warm
        // parse is decoded here at most once per edit of these bytes.
        if let Ok(text) = read_text(cache, &path) {
            store_forge_slice(cache, &text, &named, &forge_text(&text));
        }
        return config.forge_raw().clone();
    }
    let Ok(text) = read_text(cache, &path) else {
        return None;
    };
    // THE VALIDATED AUTHORITY, WHEN IT IS ALREADY CACHED FOR THESE BYTES
    // (CLOUD-2315). This prologue runs on every hook call, and the lenient parse
    // below tokenized the whole 583 KB authority to read one table — measured
    // 7.85 ms of a call budgeted at 10. Where the parse cache holds a validated
    // `Config` for exactly this text, its `forge` IS the answer; anywhere else the
    // lenient read stands as it was.
    if let CachedForge::Held(forge) = forge_from_cache(cache, &text, &path.to_string_lossy()) {
        return forge;
    }
    // THE ONE TABLE, NOT THE DOCUMENT (CLOUD-3139). The lenient parse used to
    // tokenize the whole authority to read `forge`: 54.8 M of `batten spec`'s
    // 73.1 M instructions on a cold cache. `forge_text` keeps the root keys and
    // the `forge` sections only, which is every place TOML can define `forge`.
    let slice = forge_text(&text);
    store_forge_slice(cache, &text, &named, &slice);
    forge_of_slice(&slice)
}

/// The `forge` a [`forge_text`] slice defines, if it parses and has one.
fn forge_of_slice(slice: &str) -> Option<crate::rest::Forge> {
    /// The one table this read needs. No `deny_unknown_fields`: every other
    /// key in the authority is some other reader's.
    #[derive(serde::Deserialize)]
    struct ForgeOnly {
        forge: Option<crate::rest::Forge>,
    }
    toml::from_str::<ForgeOnly>(slice)
        .ok()
        .and_then(|only| only.forge)
}

/// Bump on any change to what a forge-slice entry holds.
const FORGE_SLICE_FORMAT: &str = "batten-forge-slice-1";

/// The forge slice stored for `path`'s current bytes, when the parse cache is on
/// and the stamp still names the digest it was recorded under.
fn cached_forge_slice(cache: &ParseCache, path: &Path, named: &str) -> Option<String> {
    if !cache.state.on.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let stamp = crate::cache::stamp_in(cache.files(), path)?;
    let digest = recorded_digest(cache, named, &stamp.fields)?;
    let body = read_entry(
        cache,
        &entry_for(cache, named, "forge")?,
        &crate::cache::key(FORGE_SLICE_FORMAT, &[named.as_bytes(), &digest]),
    )?;
    String::from_utf8(body.into_vec()).ok()
}

/// Store `slice`, sliced from `text`, under the digest [`read_text`] took of it.
fn store_forge_slice(cache: &ParseCache, text: &str, named: &str, slice: &str) {
    #[cfg(test)]
    cache
        .state
        .forge_slices
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if !cache.state.on.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let (Some(digest), Some(entry)) = (
        held_digest(cache, text, named),
        entry_for(cache, named, "forge"),
    ) else {
        return;
    };
    write_entry(
        cache,
        &entry,
        &crate::cache::key(FORGE_SLICE_FORMAT, &[named.as_bytes(), &digest]),
        slice.as_bytes(),
    );
}

/// The part of a TOML document that can define the top-level `forge` key: the
/// root keys before the first header, plus every `[forge]`, `[forge.*]` and
/// `[[forge.*]]` section.
///
/// A header is recognized only outside a multi-line string, so a `[` line
/// inside a `'''` or `"""` block is content, never a section. Any other
/// spelling of `forge` would sit inside some other table, where it is a
/// different key.
fn forge_text(text: &str) -> String {
    let mut kept = String::new();
    let mut keep = true;
    let mut open: Option<&str> = None;
    for line in text.lines() {
        if open.is_none() {
            let trimmed = line.trim_start();
            if trimmed.starts_with('[') {
                let name: String = trimmed
                    .trim_start_matches('[')
                    .split(']')
                    .next()
                    .unwrap_or("")
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                keep = name == "forge" || name.starts_with("forge.");
            }
        }
        if keep {
            kept.push_str(line);
            kept.push('\n');
        }
        // ONE PASS, NOT TWO SEARCHES (CLOUD-2904): `matches(..).count()` per
        // delimiter was 22.8 M of `exec -- true`'s 36.6 M instructions, over a
        // 23 k-line authority where 625 lines hold a triple quote at all.
        let (single, double) = triple_quotes(line);
        for (delimiter, count) in [("'''", single), ("\"\"\"", double)] {
            if count % 2 == 1 {
                open = match open {
                    Some(d) if d == delimiter => None,
                    None => Some(delimiter),
                    other => other,
                };
            }
        }
    }
    kept
}

/// How many non-overlapping `'''` and `"""` runs `line` holds, read left to
/// right as `str::matches` counts them, in one pass over its bytes.
fn triple_quotes(line: &str) -> (usize, usize) {
    let bytes = line.as_bytes();
    let (mut single, mut double) = (0, 0);
    let mut at = 0;
    while let Some(offset) = bytes
        .get(at..)
        .and_then(|rest| rest.iter().position(|b| *b == b'\'' || *b == b'"'))
    {
        let start = at + offset;
        let quote = bytes[start];
        if bytes.get(start..start + 3) == Some(&[quote, quote, quote][..]) {
            if quote == b'\'' {
                single += 1;
            } else {
                double += 1;
            }
            at = start + 3;
        } else {
            at = start + 1;
        }
    }
    (single, double)
}

/// The other direction of [`parse`]: a [`Config`] back to TOML text.
///
/// **Exists so the round trip has one spelling** (CLOUD-341). The loader's
/// contract is that it either produces a valid [`Config`] or a [`UsageError`],
/// *and never a silently-wrong value* — and that last clause is only decidable by
/// re-emitting an accepted config and reading it back. Both drivers of that
/// property (the seeded one beside this loader, and the unbounded fuzz target)
/// need the emit half, and neither should reach for the TOML crate itself: a
/// second spelling of "how this config is written down" is a second authority
/// over the same bytes, and it is the half most likely to drift under a parser
/// bump — which is the very shift the property exists to catch.
///
/// # Errors
///
/// Raises a [`UsageError`] (→ exit `1`) for a config the emitter cannot write.
/// That is a **disagreement between the two halves of the config surface**
/// rather than bad input, and it is surfaced rather than tolerated: every value
/// in a `Config` reached it through [`parse`], so a shape only one half can
/// express is a finding.
pub fn emit(config: &Config) -> Result<String> {
    toml::to_string(config)
        .map_err(|err| UsageError::raise(format!("cannot re-emit the resolved config: {err}")))
}

/// The migration window applied to one config's text, ahead of the typed parse.
///
/// **Two jobs, and they are the two halves §2 names.** A key inside its window is
/// STRIPPED so `deny_unknown_fields` does not refuse it — the whole point of the
/// window is that the old spelling still loads — and its pointer is returned for
/// the caller to report. A key past expiry is REFUSED here rather than stripped,
/// because the window closing is the deprecation grammar's one hard edge; letting
/// it fall through to `deny_unknown_fields` would report it as an unknown key,
/// which is a different diagnostic with a different remedy and is the collapse
/// §7(c) exists to catch.
///
/// A key that was never ours is left alone entirely, to be refused as unknown by
/// the typed parse. This function narrows nothing and widens nothing: it only
/// moves keys the table already names.
///
/// # Errors
///
/// Raises a [`UsageError`] (→ exit `1`) when `text` is not TOML, or when a key
/// past its expiry is present.
pub fn apply_window(
    text: &str,
    source: &str,
    table: &[Deprecation],
    today: &str,
) -> Result<(String, Vec<String>)> {
    let mut parsed: toml::Table = toml::from_str(text)
        .map_err(|err| UsageError::raise(format!("invalid config {source}: {err}")))?;
    let mut reported = Vec::new();
    // Sorted, because the report is compared byte-for-byte under §6 and a TOML
    // table's iteration order is not the author's file order.
    let mut present: Vec<String> = parsed.keys().cloned().collect();
    present.sort();
    for key in present {
        match deprecation_of(table, &key, today) {
            Some(standing @ Standing::Expired { .. }) => {
                return Err(UsageError::raise(format!(
                    "invalid config {source}: {}",
                    deprecation_line(&standing)
                )));
            }
            Some(standing @ Standing::Migrating { .. }) => {
                parsed.remove(&key);
                reported.push(deprecation_line(&standing));
            }
            None => {}
        }
    }
    let text = toml::to_string(&parsed)
        .map_err(|err| UsageError::raise(format!("invalid config {source}: {err}")))?;
    Ok((text, reported))
}

/// One key's migration window: what replaces it, when the window closes, and the
/// row that owns the move (CLOUD-360).
///
/// **`expand -> migrate -> contract`, and this type is the MIDDLE stage.** Expand
/// is adding the replacement key beside the old one; migrate is this window,
/// where the old key still parses and says so; contract is removal, at which
/// point the key moves to [`RETIRED_KEYS`] and is tolerated only in a base ref.
/// The two tables are one authority read at two stages of a key's life, never two
/// places a deprecation is recorded — a key in both is a contradiction and
/// `no_key_is_both_deprecated_and_retired` refuses it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Deprecation {
    /// The top-level key, as it appears in `batten.toml`.
    pub key: &'static str,
    /// The key that replaces it, or `None` when the capability is going away
    /// with no successor — a distinction a consumer needs and which an empty
    /// string would hide.
    pub replacement: Option<&'static str>,
    /// The day the window closes, `YYYY-MM-DD`. On and after it the key is
    /// REFUSED rather than reported.
    pub expires: &'static str,
    /// The `CLOUD-*` row that owns the migration, so a consumer reading the
    /// finding can find out why.
    pub issue: &'static str,
}

/// Keys this engine still accepts and is migrating away from.
///
/// **Empty is the honest state today and is not a disabled gate.** The predicate
/// over it is exercised by [`deprecation_of`]'s own cases, which supply a table
/// rather than reading this one — the shipped table records real migrations, and
/// inventing a fake row so a fixture has something to find would put a key in the
/// published schema that no consumer should ever write. What an empty table must
/// NOT do is make the schema-removal gate vacuous, and it does not:
/// `no_key_leaves_the_schema_unannounced` reads both tables, so an empty one
/// makes every removal a finding rather than none (CLOUD-251).
pub const DEPRECATED_KEYS: &[Deprecation] = &[];

/// How a key stands against the deprecation table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Inside its window: parses, and reports.
    Migrating {
        /// The window this key is inside.
        deprecation: Deprecation,
    },
    /// Past its expiry: refused.
    Expired {
        /// The window that closed.
        deprecation: Deprecation,
    },
}

/// Where a key stands, given a table and the day it is being judged on.
///
/// **The table and the date are ARGUMENTS, not reads.** That is what makes this
/// decidable in a test without a fake row in the shipped table and without a
/// clock: a window is a comparison between two dates, and a predicate that read
/// the wall clock would answer differently tomorrow for the same commit — which
/// is the property a gate must not have.
///
/// `today` and `expires` are both `YYYY-MM-DD`, so a lexical comparison IS a
/// chronological one and no date library is bought for it. A malformed `expires`
/// sorts as some string and would silently change the verdict, which is why
/// `every_declared_expiry_is_a_date` refuses one at the table rather than here.
#[must_use]
pub fn deprecation_of(table: &[Deprecation], key: &str, today: &str) -> Option<Standing> {
    let found = table.iter().find(|row| row.key == key)?.clone();
    if today >= found.expires {
        Some(Standing::Expired { deprecation: found })
    } else {
        Some(Standing::Migrating { deprecation: found })
    }
}

/// The pointer-only diagnostic for one standing (non-negotiable rule 4).
///
/// Key, replacement, expiry and owning row — never the VALUE configured at the
/// key, which is the consumer's content and is exactly what a diagnostic quoting
/// the line would leak.
#[must_use]
pub fn deprecation_line(standing: &Standing) -> String {
    let (verdict, row) = match standing {
        Standing::Migrating { deprecation } => ("deprecated", deprecation),
        Standing::Expired { deprecation } => ("expired", deprecation),
    };
    let replacement = row.replacement.unwrap_or("none");
    format!(
        "{} {verdict} replacement={replacement} expires={} ({})",
        row.key, row.expires, row.issue
    )
}

/// The top-level keys a derived JSON Schema declares.
///
/// **Top-level only, stated rather than implied.** Both deprecation tables key on
/// a top-level `batten.toml` key — `RETIRED_KEYS` names `worktree`, not
/// `worktree.pileup` — so the removal gate compares the surface those tables can
/// actually annotate. A field disappearing from inside a `$defs` type is a real
/// change this does not see, and claiming otherwise would be the wider promise
/// CLOUD-251 calls a vacuous pass.
///
/// # Errors
///
/// Raises a [`UsageError`] (→ exit `1`) when `text` is not a JSON object carrying
/// a `properties` map — a schema this cannot read is not a schema with no keys.
pub fn schema_keys(text: &str, source: &str) -> Result<std::collections::BTreeSet<String>> {
    let parsed: batten_facts::json::Value = batten_facts::json::from_str(text)
        .map_err(|err| UsageError::raise(format!("unreadable schema {source}: {err}")))?;
    let properties = parsed
        .get("properties")
        .and_then(batten_facts::json::Value::as_object);
    let Some(properties) = properties else {
        return Err(UsageError::raise(format!(
            "unreadable schema {source}: no `properties` map, so its key set cannot be compared"
        )));
    };
    Ok(properties.keys().cloned().collect())
}

/// Keys the released schema declared that this one does not, and which neither
/// table announces (CLOUD-360 §2).
///
/// **The gate the row exists for.** A key vanishing from the published schema is
/// a silent break for every consumer whose `batten.toml` still carries it: their
/// config stops loading with an unknown-key error naming no successor. The
/// grammar's promise is that removal is always preceded by a window, and this is
/// the predicate that holds it.
///
/// Either table satisfies it, because they are consecutive stages of one life: a
/// key mid-window is in [`DEPRECATED_KEYS`] and one already contracted is in
/// [`RETIRED_KEYS`], and both mean the removal was announced.
///
/// An EMPTY deprecation table therefore makes this stricter, never weaker —
/// every removal is unannounced until somebody writes the row. That is the
/// direction CLOUD-251 asks for: the gate with nothing declared refuses rather
/// than passing quietly.
#[must_use]
pub fn removals_unannounced(
    released: &std::collections::BTreeSet<String>,
    current: &std::collections::BTreeSet<String>,
    deprecated: &[Deprecation],
    retired: &[(&str, &str)],
) -> Vec<String> {
    released
        .iter()
        .filter(|key| !current.contains(*key))
        .filter(|key| !deprecated.iter().any(|row| row.key == key.as_str()))
        .filter(|key| !retired.iter().any(|(name, _)| name == key))
        .cloned()
        .collect()
}

/// Config keys this build accepts that a **released** one did not (CLOUD-366).
///
/// [`removals_unannounced`]'s mirror, over the same two key sets, because the
/// two questions a release must answer about its schema are the same comparison
/// read in opposite directions: what went away needs a window, and what ARRIVED
/// needs the floor raised to the release carrying it.
///
/// **The floor cannot be raised in the commit that adds the column, and that is
/// structural rather than a sequencing oversight.** `min_batten_version` is
/// compared against the RUNNING build (`check_min_version`), and in this
/// repository the running build is the one built from the tree — so naming the
/// next release makes the repository refuse its own config for the whole life of
/// the PR. Measured 2026-08-11: floor `0.0.62` against a `0.0.61` build, exit
/// `1`. The floor can only name a version that already exists, so the raise
/// belongs at the release, which is the one moment the floor becomes true.
///
/// What the window costs is the DIAGNOSTIC, never the refusal, and this is worth
/// stating exactly because the fix is easy to oversell: an older binary meeting a
/// newer column still refuses through `deny_unknown_fields`, so the file is never
/// half-understood. What it reports is `unknown field` where
/// `min_batten_version` exists to say `this build is too old`.
///
/// **AND THAT SENTENCE IS TRUE AT A TERMINAL AND FALSE AT THE HOOK, WHICH IS THE
/// SURFACE THIS ENGINE EXISTS TO DEFEND** (CLOUD-1326, still open). The refusal
/// survives as an *exit code*, and on the mediated path an exit code is the whole
/// verdict: `crate::exit` makes `2` the policy denial, and `1`/`3` the only codes
/// a Batten failure produces, *so no failure path can block a call*. A config
/// this build cannot parse is a `UsageError` — exit `1` — which the harness reads
/// as a non-blocking hook error and then runs the tool anyway. Refuse and permit
/// are the same byte there.
///
/// So the window does not cost the diagnostic alone. It disarms every mediated
/// rule, silently, for as long as it is open — and in a disposable per-session
/// container the window is not "the life of the PR" but *every session that
/// provisions the released binary between a config key landing and the release
/// carrying it*. Measured 2026-09-06: floor `0.0.82`, `main` at `v0.0.145`
/// declaring `[[outcome]]`, provisioned binary `0.0.144`. `deny_unknown_fields`
/// refused exactly as designed; `no-tool-substitution`, `protected-mutation` and
/// `commit-attribution` all permitted for the whole session, and six commits
/// carrying a `trailer_deny` trailer reached the remote before a rebuild made the
/// same gate refuse the seventh.
///
/// The floor could not have helped and that is not its fault — it can only name a
/// version that already exists, per the paragraph above. What is missing is a
/// refusal that does not depend on parsing the file it is refusing over.
#[must_use]
pub fn additions_since(
    released: &std::collections::BTreeSet<String>,
    current: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    current
        .iter()
        .filter(|key| !released.contains(*key))
        .cloned()
        .collect()
}

/// Whether the floor already names the version being released (CLOUD-366).
///
/// **The discriminator a lazy implementation gets wrong.** Raising the floor on
/// every release satisfies "the floor never exceeds the build" while tracking no
/// column at all, so the carries-a-column case has to be decided separately —
/// which is what `additions` is for. With no additions the floor is left exactly
/// where it is, because a release that adds no column makes no new demand of a
/// consumer's binary.
///
/// **A FACT FOR THE RELEASE TO READ, NEVER A VERDICT ON THE COMMIT.** This is
/// true for the whole window between a column landing and the next release, and
/// that window is unavoidable: the floor is compared against the RUNNING build,
/// so the commit adding a column cannot name the release carrying it. Refusing
/// on it would refuse every column-adding commit — measured, making it a verdict
/// turned `[host]`'s own arrival (CLOUD-380) red on the branch that added it.
#[must_use]
pub fn floor_owed(additions: &[String], floor: Option<&str>, releasing: &str) -> bool {
    !additions.is_empty() && floor != Some(releasing)
}

/// Keys a **past** engine accepted and this one has retired, with the issue that
/// retired each.
///
/// `deny_unknown_fields` is total on [`Config`], which is right for the working
/// tree and wrong for a config read out of a git ref: the base was written under
/// whatever engine landed it, so a key this build has since retired makes the
/// whole file unparseable and [`parse_base`]'s caller reports "could not look"
/// about a file nobody can fix. That is not a hypothetical — it is what retiring
/// a key COSTS, measured on CLOUD-780: the change that removes `[worktree]`
/// cannot land, because `config lint` judges it against an `origin/main` that
/// still declares it, and no edit to either side resolves that.
///
/// A hand-kept census rather than a blanket leniency, and the difference is the
/// point: an unknown key that was never a Batten key is still refused in a base
/// ref exactly as in the working tree, so this buys the one case it names and
/// nothing else. A row may be dropped once no supported base can carry it.
///
/// Retirement is also why nothing is lost by ignoring these: the key names no
/// policy this build can read, so a comparison that cannot see it is not missing
/// a verdict it could otherwise have reached.
pub const RETIRED_KEYS: &[(&str, &str)] = &[
    (
        "worktree",
        "CLOUD-780: the pileup predicate and `worktree reclaim` retired with the git \
         primitives they rested on",
    ),
    (
        "waiver",
        "CLOUD-2973: no date decides a verdict, so the dated waiver table is \
         removed from the engine",
    ),
];

/// Parse a `batten.toml` read from a **git ref**, tolerating the keys
/// [`RETIRED_KEYS`] names and nothing else.
///
/// [`trust_pin::load_base`] is the one funnel every out-of-band config load passes
/// through ([`crate::lint`], [`crate::epoch`], [`crate::resolve`]'s
/// `--config-from`), so this is where the version skew between a ref and this
/// build is answered — once, rather than per caller.
///
/// The stripped table is re-serialized and handed to [`parse`], so there is one
/// validation path rather than two that could disagree. The accepted cost, and
/// the only one: a schema error in a base config is attributed to `source`
/// without its original line span, because the span belongs to bytes that no
/// longer exist. A caller reading such an error is looking at a ref, not at a
/// file they are editing.
///
/// # Errors
///
/// As [`parse`], plus a [`UsageError`] (→ exit `1`) when `text` is not TOML at
/// all.
///
/// [`trust_pin::load_base`]: crate::trust_pin::load_base
pub fn parse_base(cache: &ParseCache, text: &str, source: &str) -> Result<Config> {
    let mut table: toml::Table =
        toml::from_str(text).map_err(|err| config_error(source, text, &err))?;
    // Nothing is reported when a key is dropped: the report this feeds is a
    // comparison of two policies, and "the base declared a key this build no
    // longer has" is a fact about the build rather than about either policy.
    for (key, _why) in RETIRED_KEYS {
        table.remove(*key);
    }
    // A BASE REF MAY CARRY WHAT CLOUD-2973 REMOVED, and is compared, never
    // refused: only the working config is refused for it.
    table.remove("waiver");
    if let Some(toml::Value::Table(perf)) = table.get_mut("perf") {
        perf.remove("exempt");
    }
    // A BASE REF MAY CARRY THE LINE AND BYTE BUDGETS CLOUD-2904 REMOVED: prose
    // is bounded in tokens alone, and a ref from before that is compared, never
    // refused.
    if let Some(toml::Value::Table(budget)) = table.get_mut("budget") {
        for set in budget.iter_mut().filter_map(|(_, set)| set.as_table_mut()) {
            set.remove("max_lines");
            set.remove("max_bytes_per_file");
        }
    }
    if let Some(toml::Value::Array(rows)) = table
        .get_mut("hook")
        .and_then(toml::Value::as_table_mut)
        .and_then(|hook| hook.get_mut("handler"))
    {
        for row in rows.iter_mut().filter_map(toml::Value::as_table_mut) {
            row.remove("expires");
        }
    }
    let text = toml::to_string(&table)
        .map_err(|err| UsageError::raise(format!("invalid config {source}: {err}")))?;
    let config = parse_ungated_with(cache, &text, source, Grammar::Skewed)?;
    check_min_version(cache, &config, source)?;
    Ok(config)
}

/// The override surface: exactly what `batten.local.toml` may carry.
///
/// A **second type**, not a second reading of [`Config`], and that is the whole
/// point (CLOUD-239). The subset used to exist only as `local.*` reads inside
/// [`crate::resolve`] — invisible to a validator, so the published schema
/// vouched for keys the loader silently dropped and for one it refused outright.
/// With the surface written as a type, the schema derives from it and the two
/// cannot disagree.
///
/// `deny_unknown_fields` is what makes the refusal total and free: every
/// authority-only key (`epoch`, `marker`, `verb`, `budget`, `must_land_on`, `landed_by`,
/// `judge`, `ci`, `defects`, `provision`, `transcript`, `design`) becomes a hard
/// parse error here rather than a silently discarded tightening. A hand-maintained
/// refusal list would be a second authority, and would drift the moment a field
/// is added to [`Config`]. `hook` is
/// authority-only for a sharper one (CLOUD-91): an action *runs a command*, and
/// there is no reading of §8's raise-only rule under which an uncommitted file
/// adding one is a tightening.
///
/// Every key here is **raise-only**; [`crate::resolve`] holds that invariant,
/// and the per-field docs say which direction "raise" means.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverrideConfig {
    /// What this build could not resolve in the override file and dropped, so
    /// the rest of it still layers (CLOUD-1428, second file in the §8 chain).
    ///
    /// `skip` for [`Config::unresolvable`]'s reason: it is the loader's reading
    /// about the file, never a key an author may write, and it must not grow
    /// the published override surface.
    #[serde(skip)]
    pub unresolvable: Vec<Unresolvable>,
    /// The schema version, required exactly as the authority requires it.
    pub version: u32,
    /// Present only so the refusal can name it.
    ///
    /// Carried as a field rather than left to `deny_unknown_fields` because
    /// "authority-only, an override may not restate it" tells the author what
    /// they did wrong, where "unknown field" would suggest a typo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_batten_version: Option<String>,
    /// Present only so the refusal can name it, for `min_batten_version`'s
    /// reason: the engine pin is the committed authority's alone (CLOUD-2061).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<crate::config_model::Pin>,
    /// Raised, never lowered: a committed `strict` cannot be relaxed here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strictness: Option<Strictness>,
    /// Raised, never lowered: a committed `true` cannot be turned off here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail_on_warning: Option<bool>,
    /// A clone's own word on the session notice (CLOUD-2279), read before the
    /// committed one. Not policy-bearing: the notice gates nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_notice: Option<bool>,
    /// Rules this file **adds**. Redefining a committed id is refused.
    #[serde(default, rename = "rule", skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    /// Scope narrowing, and **excludes only** — a plain include is refused.
    ///
    /// Includes union, so a local include could only ever *widen* the set,
    /// which is exactly what §8's raise-only clause forbids. Excludes are purely
    /// subtractive, so appending them to the authority's ordered list is
    /// provably narrowing and needs no reasoning about entry order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Protected paths this file **adds** — §8's "add protected paths" verbatim.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<String>,
    /// Unlanded paths this file **adds**; an include-only set, like `protected`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlanded: Vec<String>,
    /// `exec` output predicates this file **adds**. A duplicate id is refused.
    #[serde(
        default,
        rename = "exec_pattern",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub exec_patterns: Vec<crate::config_model::OutputPattern>,
    /// Redirects this file **adds**. A duplicate glob is refused.
    ///
    /// Needs no raise-only clamp, and that is a decision rather than an
    /// oversight: a redirect changes what a refusal *says*, never whether it
    /// fires, so there is no bar here to lower. Refusing a redefinition is
    /// coherence with the other append-only tables.
    #[serde(default, rename = "redirect", skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<crate::config_model::Redirect>,
    /// Present only so the refusal can name it (CLOUD-2973): the dated
    /// `[[waiver]]` table is removed from the engine, here as in the authority.
    #[serde(default, rename = "waiver", skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub waivers: Option<batten_facts::json::Value>,
}

/// Parse an *override* layer, without the [`Config::min_batten_version`] gate.
///
/// `min_batten_version` is an **authority-only** key: [`crate::resolve`] refuses
/// a `batten.local.toml` that sets it at all. Gating on it here would fire
/// first and replace that refusal — telling an author their binary is too old
/// when the real problem is that they set the key in a file that may not carry
/// it. The more specific message is the useful one, so the override layer parses
/// ungated and lets the authority-only check speak.
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) for a malformed file, an unsupported
/// `version`, a table that fails its own validator, or **any key outside the
/// override surface** — including one that is perfectly valid in the file it was
/// copied from, which is the case this type exists to catch.
pub fn parse_override(
    files: &dyn crate::fsio::files::Files,
    text: &str,
    source: &str,
) -> Result<OverrideConfig> {
    // THE SAME PRUNE THE AUTHORITY GETS, for the same measured reason. A key
    // this build predates in `batten.local.toml` used to fail the whole
    // resolution — and `resolve` is upstream of every verb, so exit `1` there
    // is the mediated path failing open with every gate off. The narrowness of
    // the override surface is not what is being relaxed: an unknown key still
    // enforces nothing and is still named. What changes is that it costs its
    // own row or key instead of the file.
    let (mut config, dropped) = if let Ok(config) = toml::from_str::<OverrideConfig>(text) {
        (config, Vec::new())
    } else {
        // COMPUTED HERE, NOT ABOVE. This is the failure arm; the clean path
        // must never reach it. Bound eagerly it cost a second full
        // `toml::Table` parse of the authority AND a whole schemars
        // derivation on EVERY invocation — measured at 1.77x on
        // `passthrough`, the path that does the least work of any.
        let pruned = prune_unresolvable::<OverrideConfig>(
            text,
            binary_is_behind_the_config(files, source, text),
        );
        let config = match pruned.config {
            Some(config) => config,
            None => toml::from_str(&pruned.text)
                .map_err(|err| config_error(source, &pruned.text, &err))?,
        };
        (config, pruned.dropped)
    };
    config.unresolvable = dropped;
    if config.version != SUPPORTED_VERSION {
        return Err(UsageError::raise(format!(
            "unsupported config version {} in {source}; this build supports version {SUPPORTED_VERSION}",
            config.version
        )));
    }
    // The same validators the authority runs, over the same tables. An override
    // row is a policy row: one that loads here and gates nothing is the defect
    // CLOUD-242 named, and it does not become acceptable for being uncommitted.
    under(
        Native::RuleTableRefused,
        crate::config_check::rules::validate_in(&config.rules, text, source),
    )?;
    under(
        Native::OutputTableRefused,
        crate::config_check::outputs::validate(&config.exec_patterns),
    )?;
    under(
        Native::WaiverTableRefused,
        refuse_dated("waiver", config.waivers.is_some()),
    )?;
    // Always metered: an override is never read from a ref (CLOUD-1642).
    under(Native::ProseColumnRefused, meter_text(&config))?;
    Ok(config)
}

/// The override surface's JSON schema, derived from [`OverrideConfig`].
///
/// A second artifact rather than a second reading of the first: `.taplo.toml`
/// binds `batten.local.toml` to this one, so an editor and `taplo lint` agree
/// with the loader about which keys that file may carry.
///
/// # Errors
///
/// Returns an error when the schema cannot be serialized.
pub fn override_schema() -> Result<String> {
    let mut schema = schemars::schema_for!(OverrideConfig);
    cap_text_leaves(&mut schema)?;
    Ok(batten_facts::json::to_string_pretty(&schema)?)
}

/// Attach a table's declared class to a validator's refusal (CLOUD-1313).
///
/// # Why the class is attached HERE and not at the raise site
///
/// The twelve `VALIDATED_AT_LOAD` validators raise from ~172 sites, and only
/// about thirty of those sit at a top-level `validate` — the rest are in
/// per-entry helpers (`validate_shape`, `Rule::validate_*`), several of them
/// shared between tables. A class per site is therefore unbuildable, and a class
/// per site is also the wrong grain: what a reader needs to know first is which
/// TABLE would not load, and the message the validator already composed says
/// which row and key. That is the same division `[[verdict]]` draws between a
/// class and its subjects.
///
/// So the call site is the one place that knows the table, and it is the only
/// place that has to change.
///
/// # What it deliberately does not do
///
/// It classes a [`UsageError`] that carries none, and passes everything else
/// through untouched — an internal failure stays internal (exit `3`), and an
/// error that already names a class keeps it. Rewording the refusals themselves
/// is outside CLOUD-1313.
/// The keys CLOUD-2973 removed from the engine, which a working config may not
/// carry: `waiver`, `[perf] exempt`, and `expires` on a `[[hook.handler]]` row.
/// [`parse_base`] drops each before it parses, so a base ref still compares.
const DATED_KEYS: [&str; 3] = ["waiver", "perf.exempt", "hook.handler.expires"];

/// Refuse a present dated `key` (one of [`DATED_KEYS`]), naming it and the row
/// that removed it.
fn refuse_dated(key: &str, present: bool) -> Result<()> {
    if present {
        return Err(UsageError::raise(format!(
            "`{key}` is removed (CLOUD-2973): no date decides a verdict, so a dated \
             waiver, exemption or handler expiry has no meaning; delete it"
        )));
    }
    Ok(())
}

/// [`refuse_dated`] over each of [`DATED_KEYS`] in `config`.
fn refuse_dated_tables(config: &Config) -> Result<()> {
    refuse_dated(DATED_KEYS[0], config.waivers_raw().is_some())?;
    refuse_dated(
        DATED_KEYS[1],
        config
            .perf_raw()
            .as_ref()
            .is_some_and(|perf| perf.exempt.is_some()),
    )?;
    refuse_dated(
        DATED_KEYS[2],
        config
            .hook_raw()
            .as_ref()
            .is_some_and(|hook| hook.handlers.iter().any(|row| row.expires.is_some())),
    )
}

fn under<T>(native: crate::error::Native, result: Result<T>) -> Result<T> {
    result.map_err(|err| match err.downcast::<UsageError>() {
        Ok(usage) if usage.verdict.is_none() => UsageError::raise_as(native, usage.message),
        Ok(usage) => anyhow::Error::new(usage),
        Err(other) => other,
    })
}

// --- config prose length (CLOUD-1642) -----------------------------------------
//
// House style §6 makes one exception to pointer-only output: config prose that
// Batten echoes back (`policy explain`, `policy rule`, a first sighting). This is
// that exception's VOLUME half. Every string a config declares is held to a cap
// at load — refused, never truncated, because a truncated reason is a remedy
// missing its second half — and the derived schemas carry the same cap as
// `maxLength`, so an editor refuses what the loader refuses.

/// One config column held to a cap tighter than [`TEXT_MAX`] (CLOUD-1642).
///
/// `path` is the serialized TOML spelling: `.` joins keys, `[]` marks an array
/// element (a string array's element too, `startup[].check[]`), and `*` marks a
/// map value (`program.*.command`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextColumn {
    /// The column, in the spelling above.
    pub path: &'static str,
    /// The longest value it may hold, in characters (`chars().count()`, the
    /// unit JSON Schema's `maxLength` counts in).
    pub cap: usize,
}

/// The sentence tier: a route, a remedy, a note.
///
/// MEASURED 2026-10-03 at `4ed344a`: the tier's largest committed value is
/// `verdict[].withdrawn` at 495 characters, rounded up to the next multiple of
/// 512. A growth bound over what exists, not a target for it.
pub const SENTENCE_MAX: usize = 512;

/// The remedy tier: a rule's `reason`, which a first sighting prints as the
/// class doc's `Do:` (CLOUD-2143).
///
/// CHOSEN FROM THE DOC BUDGET, NOT MEASURED: the full arm a first sighting
/// pays is the line, the gloss and the doc, and the doc is 160 tokens with the
/// class's own `do`. A remedy that replaces that `do` gets about 60 tokens of
/// it, which is 240 characters at bytes/4. Rationale is not a remedy: it goes in
/// the row's comment block, which `policy explain --history` prints.
pub const REMEDY_MAX: usize = 240;

/// The paragraph tier, and the ceiling for every column not listed tighter.
///
/// MEASURED 2026-10-03 at `4ed344a`: the largest string in any column of this
/// repository's config, its example, the init starter or the vendored registry
/// is 1402 characters (a `[[rule]]` reason), rounded up to the next multiple of
/// 512. A column added later is bounded by this from its first commit, with no
/// classification owed.
pub const TEXT_MAX: usize = 1536;

const fn column(path: &'static str, cap: usize) -> TextColumn {
    TextColumn { path, cap }
}

/// The columns held tighter than [`TEXT_MAX`], plus the paragraph columns named
/// so a reader sees them (CLOUD-1642).
///
/// The one authority over config prose length: the load meter and both derived
/// schemas read it, so a column cannot be capped in one and not the other. The
/// line tier reuses [`crate::verdict::GLOSS_MAX`] rather than restating it — that
/// number is CHOSEN, and says so where it is declared.
pub const TEXT_CENSUS: &[TextColumn] = &[
    // Line.
    column("verdict[].gloss", crate::verdict::GLOSS_MAX),
    column("startup[].gloss", crate::verdict::GLOSS_MAX),
    column("vocabulary.subject[].gloss", crate::verdict::GLOSS_MAX),
    column("vocabulary.action[].gloss", crate::verdict::GLOSS_MAX),
    column("vocabulary.condition[].gloss", crate::verdict::GLOSS_MAX),
    // Sentence.
    column("verdict[].withdrawn", SENTENCE_MAX),
    column("verdict[].route[].precondition", SENTENCE_MAX),
    column("verdict[].route[].target", SENTENCE_MAX),
    column("rule[].no_fix_reason", SENTENCE_MAX),
    column("rule[].no_retry_reason", SENTENCE_MAX),
    column("redirect[].mutation", SENTENCE_MAX),
    column("redirect[].read", SENTENCE_MAX),
    column("verb[].redirect", SENTENCE_MAX),
    column("exec_pattern[].reason", SENTENCE_MAX),
    column("verify_environment_pattern[].reason", SENTENCE_MAX),
    column("deferral[].reason", SENTENCE_MAX),
    // Remedy.
    column("rule[].reason", REMEDY_MAX),
    // Paragraph.
    column("rule[].criteria", TEXT_MAX),
    column("verdict[].class", TEXT_MAX),
];

/// The cap a column's values are held to: its census row, else [`TEXT_MAX`].
///
fn text_cap(path: &str) -> usize {
    for column in TEXT_CENSUS {
        if column.path == path {
            return column.cap;
        }
    }
    TEXT_MAX
}

/// Join census segments: `.` between keys, nothing before an element marker.
fn join_segments<'a>(segments: impl Iterator<Item = &'a str>) -> String {
    let mut joined = String::new();
    for segment in segments {
        if segment.is_empty() {
            continue;
        }
        if !joined.is_empty() && !segment.starts_with('[') {
            joined.push('.');
        }
        joined.push_str(segment);
    }
    joined
}

/// Every serialized string over its column's cap, as pointers (CLOUD-1642).
///
/// Each offender is `<path with indices> <len> over <cap>` — for example
/// `startup[0].gloss 121 over 120` — in serialization order, and never the
/// value (rule 4). `prefix` names the root, so a bare table can be metered as
/// the column it would be in a config (`"verdict"` for the vendored registry).
pub(crate) fn text_offenders<T: Serialize + ?Sized>(
    prefix: &'static str,
    value: &T,
) -> Vec<String> {
    let mut meter = TextMeter {
        path: vec![prefix],
        pointer: vec![prefix.to_owned()],
        index: Vec::new(),
        key: String::new(),
        offenders: Vec::new(),
    };
    if let Err(error) = value.serialize(&mut meter) {
        // Loud rather than a pass: a value the meter could not walk was not
        // measured, and an empty list would read as "measured and clean".
        meter.offenders.push(format!(
            "{} unmeterable ({error})",
            join_segments(meter.pointer.iter().map(String::as_str))
        ));
    }
    meter.offenders
}

/// Refuse a value carrying any over-cap string, naming every offender at once.
fn meter_text<T: Serialize>(value: &T) -> Result<()> {
    let offenders = text_offenders("", value);
    if offenders.is_empty() {
        Ok(())
    } else {
        Err(UsageError::raise(offenders.join(", ")))
    }
}

/// A `serde::Serializer` that measures strings and writes nothing.
///
/// One serde pass and no `serde_json::Value`: `hook` resolves the config on every
/// adjudicated call, so the meter is on the mediated path's budget. Map keys and
/// unit-variant names are identifiers and enum values, never authored prose, so
/// they are not metered.
struct TextMeter {
    /// Where the serializer is, in census spelling.
    path: Vec<&'static str>,
    /// The same, with each element index and map key filled in, for the pointer.
    pointer: Vec<String>,
    /// The next element index of each open sequence.
    index: Vec<usize>,
    /// The map key whose value is about to be serialized.
    key: String,
    /// Every pointer found over its cap.
    offenders: Vec<String>,
}

impl TextMeter {
    fn meter(&mut self, value: &str) {
        // A byte length bounds the character count from above and no cap is
        // below the line tier, so a short string costs one comparison.
        if value.len() <= crate::verdict::GLOSS_MAX {
            return;
        }
        let len = value.chars().count();
        let cap = text_cap(&join_segments(self.path.iter().copied()));
        if len > cap {
            let at = join_segments(self.pointer.iter().map(String::as_str));
            self.offenders.push(format!("{at} {len} over {cap}"));
        }
    }

    fn open_sequence(&mut self) {
        self.path.push("[]");
        self.index.push(0);
    }

    fn close_sequence(&mut self) {
        self.path.pop();
        self.index.pop();
    }

    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> std::result::Result<(), MeterError> {
        let at = self.index.last().copied().unwrap_or_default();
        self.pointer.push(format!("[{at}]"));
        let result = value.serialize(&mut *self);
        self.pointer.pop();
        if let Some(next) = self.index.last_mut() {
            *next += 1;
        }
        result
    }

    fn field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.path.push(key);
        self.pointer.push(key.to_owned());
        let result = value.serialize(&mut *self);
        self.path.pop();
        self.pointer.pop();
        result
    }
}

/// The meter's error: only ever a serde `custom` message.
#[derive(Debug)]
struct MeterError(String);

impl std::fmt::Display for MeterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for MeterError {}

impl serde::ser::Error for MeterError {
    fn custom<T: std::fmt::Display>(message: T) -> Self {
        MeterError(message.to_string())
    }
}

impl serde::Serializer for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, _: bool) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_i8(self, _: i8) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_i16(self, _: i16) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_i32(self, _: i32) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_i64(self, _: i64) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_u8(self, _: u8) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_u16(self, _: u16) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_u32(self, _: u32) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_u64(self, _: u64) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_f32(self, _: f32) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_f64(self, _: f64) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_char(self, _: char) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_str(self, value: &str) -> std::result::Result<(), MeterError> {
        self.meter(value);
        Ok(())
    }
    fn serialize_bytes(self, _: &[u8]) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_none(self) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(
        self,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> std::result::Result<(), MeterError> {
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.field(variant, value)
    }
    fn serialize_seq(self, _: Option<usize>) -> std::result::Result<Self, MeterError> {
        self.open_sequence();
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> std::result::Result<Self, MeterError> {
        self.open_sequence();
        Ok(self)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> std::result::Result<Self, MeterError> {
        self.open_sequence();
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> std::result::Result<Self, MeterError> {
        self.path.push(variant);
        self.pointer.push(variant.to_owned());
        self.open_sequence();
        Ok(self)
    }
    fn serialize_map(self, _: Option<usize>) -> std::result::Result<Self, MeterError> {
        self.path.push("*");
        Ok(self)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> std::result::Result<Self, MeterError> {
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> std::result::Result<Self, MeterError> {
        self.path.push(variant);
        self.pointer.push(variant.to_owned());
        Ok(self)
    }
}

impl serde::ser::SerializeSeq for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_element<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.element(value)
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        self.close_sequence();
        Ok(())
    }
}

impl serde::ser::SerializeTuple for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_element<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.element(value)
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        self.close_sequence();
        Ok(())
    }
}

impl serde::ser::SerializeTupleStruct for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.element(value)
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        self.close_sequence();
        Ok(())
    }
}

impl serde::ser::SerializeTupleVariant for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.element(value)
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        self.close_sequence();
        self.path.pop();
        self.pointer.pop();
        Ok(())
    }
}

impl serde::ser::SerializeMap for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_key<T: Serialize + ?Sized>(
        &mut self,
        key: &T,
    ) -> std::result::Result<(), MeterError> {
        // An identifier, never metered; captured only to fill the pointer.
        self.key = match batten_facts::json::to_value(key) {
            Ok(batten_facts::json::Value::String(key)) => key,
            Ok(other) => other.to_string(),
            Err(error) => return Err(MeterError(error.to_string())),
        };
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.pointer.push(std::mem::take(&mut self.key));
        let result = value.serialize(&mut **self);
        self.pointer.pop();
        result
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        self.path.pop();
        Ok(())
    }
}

impl serde::ser::SerializeStruct for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.field(key, value)
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        Ok(())
    }
}

impl serde::ser::SerializeStructVariant for &mut TextMeter {
    type Ok = ();
    type Error = MeterError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> std::result::Result<(), MeterError> {
        self.field(key, value)
    }
    fn end(self) -> std::result::Result<(), MeterError> {
        self.path.pop();
        self.pointer.pop();
        Ok(())
    }
}

/// Set `maxLength` on every text leaf of a derived schema, from the census
/// (CLOUD-1642).
///
/// Walks `properties` (a key segment), `items` and `prefixItems` (`[]`),
/// `additionalProperties` and `patternProperties` (`*`), `$ref` into `$defs`,
/// and the combinators (no segment). A leaf is a schema whose `type` is or holds
/// `"string"` and that carries no `enum` or `const`. The array schema itself gets
/// no `maxLength`; its string `items` do, under `<path>[]`.
///
/// # Errors
///
/// A `$def` reached under two paths whose caps differ cannot carry both, so it
/// is refused — naming the leaf and both paths — rather than silently capped by
/// whichever path the walk reached first.
///
/// In place on the `Schema` rather than through a `serde_json::Value`: `Schema`
/// serializes its keywords in its own order, which a round-trip would lose.
fn cap_text_leaves(schema: &mut schemars::Schema) -> Result<()> {
    let root = schema.as_value().clone();
    let mut caps = std::collections::BTreeMap::new();
    collect_text_leaves(&root, &root, "", "", &mut Vec::new(), &mut caps)?;
    for (at, (cap, _)) in caps {
        if let Some(batten_facts::json::Value::Object(leaf)) = schema.pointer_mut(&at) {
            leaf.insert("maxLength".to_owned(), cap.into());
        }
    }
    Ok(())
}

/// One JSON-pointer token, escaped.
fn pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// Extend a census path by one segment, in [`join_segments`]' spelling.
fn extend_path(path: &str, segment: &str) -> String {
    join_segments([path, segment].into_iter())
}

/// The recursive half of [`cap_text_leaves`]: record `(cap, path)` per leaf.
fn collect_text_leaves(
    root: &batten_facts::json::Value,
    node: &batten_facts::json::Value,
    at: &str,
    path: &str,
    visiting: &mut Vec<String>,
    caps: &mut std::collections::BTreeMap<String, (usize, String)>,
) -> Result<()> {
    let Some(object) = node.as_object() else {
        return Ok(());
    };
    if let Some(name) = object
        .get("$ref")
        .and_then(batten_facts::json::Value::as_str)
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        && !visiting.iter().any(|seen| seen == name)
        && let Some(def) = root.get("$defs").and_then(|defs| defs.get(name))
    {
        visiting.push(name.to_owned());
        let def_at = format!("/$defs/{}", pointer_token(name));
        collect_text_leaves(root, def, &def_at, path, visiting, caps)?;
        visiting.pop();
    }
    let typed_text = match object.get("type") {
        Some(batten_facts::json::Value::String(kind)) => kind == "string",
        Some(batten_facts::json::Value::Array(kinds)) => kinds.iter().any(|kind| kind == "string"),
        _ => false,
    };
    if typed_text && !object.contains_key("enum") && !object.contains_key("const") {
        let cap = text_cap(path);
        if let Some((held, first)) = caps.get(at) {
            if *held != cap {
                return Err(anyhow::anyhow!(
                    "schema leaf `{at}` is reached as `{first}` (cap {held}) and as `{path}` (cap \
                     {cap}); one `$def` cannot carry two caps"
                ));
            }
        } else {
            caps.insert(at.to_owned(), (cap, path.to_owned()));
        }
    }
    if let Some(batten_facts::json::Value::Object(properties)) = object.get("properties") {
        for (key, child) in properties {
            let child_at = format!("{at}/properties/{}", pointer_token(key));
            collect_text_leaves(
                root,
                child,
                &child_at,
                &extend_path(path, key),
                visiting,
                caps,
            )?;
        }
    }
    let element = extend_path(path, "[]");
    match object.get("items") {
        Some(items @ batten_facts::json::Value::Object(_)) => {
            collect_text_leaves(
                root,
                items,
                &format!("{at}/items"),
                &element,
                visiting,
                caps,
            )?;
        }
        Some(batten_facts::json::Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                let item_at = format!("{at}/items/{index}");
                collect_text_leaves(root, item, &item_at, &element, visiting, caps)?;
            }
        }
        _ => {}
    }
    if let Some(batten_facts::json::Value::Array(items)) = object.get("prefixItems") {
        for (index, item) in items.iter().enumerate() {
            let item_at = format!("{at}/prefixItems/{index}");
            collect_text_leaves(root, item, &item_at, &element, visiting, caps)?;
        }
    }
    let value_path = extend_path(path, "*");
    if let Some(additional @ batten_facts::json::Value::Object(_)) =
        object.get("additionalProperties")
    {
        let child_at = format!("{at}/additionalProperties");
        collect_text_leaves(root, additional, &child_at, &value_path, visiting, caps)?;
    }
    if let Some(batten_facts::json::Value::Object(patterns)) = object.get("patternProperties") {
        for (key, child) in patterns {
            let child_at = format!("{at}/patternProperties/{}", pointer_token(key));
            collect_text_leaves(root, child, &child_at, &value_path, visiting, caps)?;
        }
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        if let Some(batten_facts::json::Value::Array(branches)) = object.get(combinator) {
            for (index, branch) in branches.iter().enumerate() {
                let branch_at = format!("{at}/{combinator}/{index}");
                collect_text_leaves(root, branch, &branch_at, path, visiting, caps)?;
            }
        }
    }
    for conditional in ["if", "then", "else"] {
        if let Some(branch) = object.get(conditional) {
            let branch_at = format!("{at}/{conditional}");
            collect_text_leaves(root, branch, &branch_at, path, visiting, caps)?;
        }
    }
    Ok(())
}

/// The shared body: deserialize and check the schema `version`.
/// Prove every declared table well formed, each refusal naming its own class.
///
/// # Why this is its own function
///
/// It is the whole of what "the config loaded" means beyond deserializing, and
/// it is what `every_load_time_validator_refuses_under_a_declared_class` reads:
/// a census over a body that also carried the deserialize and the version gate
/// would be scanning text that has nothing to do with what it decides.
///
/// Called from [`parse_ungated`] rather than from `parse`, so an override layer
/// is held to the same table rules — `batten.local.toml` may add rows, and a
/// raise-only override that adds an inert one has still written something that
/// cannot mean anything.
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) under the class of whichever table
/// refused; see [`under`].
/// The remedies `[[redirect]]` and `[[verb]]` carry, resolved against the command
/// surface and the rule table (CLOUD-1189).
///
/// Here rather than in `redirect::validate` because it is the one clause needing
/// a THIRD table — the `[[rule]]` ids — and a validator reaching past its own
/// argument for them is how one table's checker quietly becomes the config's.
///
/// Both remedy tables in ONE call, because they answer one question and two
/// spellings of "does this remedy name a real command" is the drift a shared
/// question does not survive — `verdict-routes-resolve`'s note about the two
/// sources of "what tasks exist" is the same reasoning one table over.
///
/// Split out of [`validate_tables`] rather than inlined: that function crossed
/// the 100-line lint when this branch and `main` each landed a table into it,
/// and this is the block with a rationale of its own rather than one more
/// `under(...)` call in the list.
/// THE LAP IS ITS DECLARED GROUPS (CLOUD-3129, CLOUD-2974 Part 5). `[land]
/// verify` named a command the engine cannot see into — a task runner's,
/// typically — so a lap's checks lived outside the one table. A config that
/// still sets it is refused at load, pointing at `groups`.
fn validate_land(config: &Config) -> Result<()> {
    if config
        .land()
        .as_ref()
        .is_some_and(|land| !land.verify.is_empty())
    {
        return Err(crate::error::UsageError::raise(
            "`[land] verify` is retired: declare the lap as `[land] groups`, the step \
             table's groups the verify stage runs in order, and `[land] receipt`",
        ));
    }
    Ok(())
}

fn validate_remedy_tables(config: &Config) -> Result<()> {
    // THE STEP TABLE'S NAMES TOO (CLOUD-3129): a remedy naming
    // `batten step run <id>` or `batten step graph run <group>` names a declared
    // step or group, and resolving only rule ids refused every one of them —
    // which is how refusals kept pointing at a task runner instead.
    let rule_ids: Vec<String> = config
        .rules_raw()
        .iter()
        .map(|rule| rule.id.clone())
        .chain(
            config
                .steps()
                .iter()
                .flat_map(|step| std::iter::once(step.id.clone()).chain(step.group.clone())),
        )
        .collect();
    let remedies = config
        .redirects_raw()
        .iter()
        .flat_map(|entry| {
            std::iter::once((
                format!("redirect[{}].mutation", entry.glob),
                entry.mutation.as_str(),
            ))
            .chain(
                entry
                    .read
                    .as_deref()
                    .map(|read| (format!("redirect[{}].read", entry.glob), read)),
            )
        })
        .chain(config.verbs_raw().iter().filter_map(|verb| {
            verb.redirect
                .as_deref()
                .map(|text| (format!("verb[{}].redirect", verb.verb), text))
        }));
    under(
        Native::RemedyUnresolved,
        crate::config_check::redirect::validate_remedies(remedies, &rule_ids),
    )
}

/// The two tables a POLICY MODULE reads by id, refused at parse.
///
/// Grouped because they are one thing: a consumer-declared vocabulary that a
/// module reaches by name and that decides nothing on its own. `[[pattern]]`
/// gives one concept one spelling; `[[traversal]]` (CLOUD-1866) gives one walk
/// one declaration. Every clause in either is a property of the ROW — an id that
/// is unique, an expression that parses, a stop condition declared whole, a
/// bound that is a budget — so both are knowable without a tree and belong where
/// a config fault is reported (house style §8).
///
/// Their own function rather than two calls inside [`validate_tables`], which is
/// at the line budget: the lint refusing a 101st line is what says a sequence
/// this long wants grouping rather than one more entry.
/// The `[[pattern]]` table in full, under its declared class (CLOUD-2904):
/// what a verb that judges the config runs, since load checks ids alone. A row
/// that will not parse or translate is a `pattern declare refused` usage error,
/// exactly as the load-time check reported it before it went lazy.
///
/// # Errors
///
/// A classed [`UsageError`] naming the offending row.
pub fn validate_patterns(patterns: &[crate::pattern::NamedPattern]) -> Result<()> {
    under(
        Native::PatternTableRefused,
        crate::pattern::validate_full(patterns),
    )
}

fn validate_module_vocabulary(config: &Config) -> Result<()> {
    under(
        Native::PatternTableRefused,
        crate::pattern::validate(config.patterns_raw()),
    )?;
    under(
        Native::TraversalTableRefused,
        crate::traversal::validate(config.traversals_raw()),
    )?;
    under(
        Native::RegisterTableRefused,
        crate::register::validate(config.registers_raw()),
    )
}

fn validate_tables(config: &Config, text: &str, source: &str, grammar: Grammar) -> Result<()> {
    // The verb table is validated here, at load, because nothing else validates
    // it anywhere: `verbs::validate` had no caller outside its own tests, so a
    // `[[verb]]` row that is inert — `effect = "read"` in a table named for
    // mutation, matching nothing while reading as covered — loaded clean, as did
    // a verb declared twice. A refusal with no call site is prose (non-negotiable
    // rule 2), and this one was asserted present by a doc comment, a merged PR
    // body and a passing test that reached past `parse` to call the validator by
    // hand (CLOUD-242).
    //
    // In `parse_ungated` rather than `parse` so an override layer is held to it
    // too: `batten.local.toml` may add verb rows, and a raise-only override that
    // adds an inert one has still written something that cannot mean anything.
    under(
        Native::VerbTableRefused,
        crate::verbs::validate(config.verbs_raw()),
    )?;
    // The deferral table, at parse for the same reason (CLOUD-759): a row whose
    // `reaches` is not a version could never be compared, so it would read as a
    // watched condition while nothing watched it.
    under(
        Native::DeferralTableRefused,
        crate::deferral::validate(config.deferrals_raw()),
    )?;
    // The post-tool signature table, at parse for the pattern table's reason
    // (CLOUD-945): a row naming a class this build cannot resolve is an arm that
    // fires on nothing, and a declared-but-dead arm reads as coverage while its
    // route has never been walked.
    under(
        Native::OutcomeTableRefused,
        crate::outcome::validate(config.outcome_raw()),
    )?;
    // The named-regex table, at parse for the identical reason (CLOUD-885): a
    // malformed expression is a config fault, and refusing it here means
    // `config lint` and `doctor` catch it rather than a mediated call
    // discovering it at adjudication, which is the worst time and the wrong exit
    // class (house style §8).
    validate_module_vocabulary(config)?;
    // The refusal vocabulary, at parse for the identical reason (CLOUD-1050).
    // Every clause is a property of the TABLE — a token's prefix, a gloss that
    // is one line, a route list that is not an override alone, a tombstone chain
    // that terminates — so it is knowable without a tree and belongs where a
    // config fault is reported. Registry EQUALITY against what the modules
    // actually emit needs the compiled bundles and lives in `policy::load`.
    under(
        Native::VerdictTableRefused,
        crate::verdict::validate(config.verdicts_raw(), config.vocabulary_raw()),
    )?;
    // THE RULE-ID GRAMMAR (CLOUD-1638), here rather than in `rules::validate`
    // because this is where both halves are in scope: the ids are on the rule
    // table and the words they must be drawn from are on the vocabulary, and a
    // validator holding one cannot decide the other.
    //
    // Under `RuleTableRefused` rather than `VerdictTableRefused`: what is being
    // refused is a `[[rule]]` row, and the class the fault is filed under is
    // read by a consumer trying to find the row to fix.
    //
    // The opt-out is the vocabulary's own, inherited rather than restated — a
    // consumer that declares no lists cannot satisfy membership, so demanding
    // it would be a refusal with no fix available. That is the same exemption
    // `verdict::validate` grants a registry with no vocabulary, and it must be
    // the same one, or the two names diverge on exactly the trees that have
    // adopted neither.
    // SKEW IS NOT A VERDICT (CLOUD-1638). A config read from a git ref is read to
    // be COMPARED, and an id predating this build's grammar is the same shape as
    // a key this build has since retired: enforcing it there makes ADOPTING the
    // grammar unlandable, because the base of every comparison is the revision
    // before the adoption.
    if !config.vocabulary_raw().is_empty() && grammar == Grammar::Enforced {
        // A COLLAPSED ID IS GOVERNED BY THE CLASS REGISTRY, NOT BY THIS LIST.
        //
        // Where the id IS a class token, the class's own validation already
        // holds it to a grammar, and checking it again here would be a second
        // authority over one name — the defect this row exists to remove,
        // reintroduced by the row's own gate. It is not hypothetical: the
        // collapse arm renames the trunk-based preset's row to `trunk push
        // forced`, and `trunk` is a VENDORED word that no consumer vocabulary
        // declares. Held to this list, the two arms of CLOUD-1638 would refuse
        // each other and no tree could satisfy both.
        // ALL THREE SOURCES OF A CLASS TOKEN, and the third is the one that
        // matters here: `trunk push forced` is neither a consumer row nor a
        // native site but a VENDORED PRESET's, and a set built from the first
        // two refuses it — measured, twice, before this line was written.
        // A RETIRED CONSUMER ROW IS NOT FILTERED OUT, and the asymmetry with
        // `policy::collidable_tokens` — which does filter one — is deliberate
        // rather than an oversight. That set answers "could this name COLLIDE
        // with a live class", where a tombstone is not a name in use; this one
        // answers "is this name already held to the grammar by the class
        // registry", and `verdict::validate_one` holds EVERY declared row to it,
        // tombstones included. So a retired consumer token is three declared
        // vocabulary words by the time this line reads it, and filtering it here
        // would move it to a checker that reaches the identical verdict — a
        // second authority over one name, which is the shape the exemption
        // itself exists to avoid. The vendored and native halves stay unfiltered
        // for the other reason: they are never held to a consumer's lists at all.
        let vendored = crate::config_check::preset::verdict_rows();
        let declared: std::collections::BTreeSet<&str> = config
            .verdicts_raw()
            .iter()
            .map(|entry| entry.id.as_str())
            .chain(vendored.iter().map(|entry| entry.id.as_str()))
            .chain(crate::verdict::native_tokens().iter().copied())
            .collect();
        under(Native::RuleTableRefused, {
            let mut first = Ok(());
            for rule in config.rules_raw() {
                if declared.contains(rule.id.as_str()) {
                    continue;
                }
                if let Err(error) = crate::verdict::check_rule_id(&rule.id, config.vocabulary_raw())
                {
                    first = Err(error);
                    break;
                }
            }
            first
        })?;
    }
    under(
        Native::RedirectTableRefused,
        crate::config_check::redirect::validate(config.redirects_raw()),
    )?;
    validate_remedy_tables(config)?;
    validate_land(config)?;
    // And the MCP table, at load for the identical reason (CLOUD-1260). Every
    // clause is a property of the TABLE — a duplicated id, a path that would
    // leave its root, a reduction over no fields at all — so it is knowable
    // without a network and belongs where a config fault is reported, rather than
    // being discovered by the one dispatch that needed it.
    if let Some(mcp) = &config.mcp_raw() {
        crate::config_check::mcp::validate(mcp)?;
    }
    // And `[receipt] verified_by`, which names checks that must be WRITABLE
    // (review of #848). `receipt record` and `receipt status` already refuse a
    // name that is not an identifier, and this table was held to no such rule —
    // so a row naming one loaded clean, no receipt for it could ever be written,
    // and `receipt verified` reported it missing forever, pointing at the
    // absence rather than at the name that guaranteed it. The inert-typo class
    // every table above is refused at load for.
    if let Some(receipt) = &config.receipt_raw() {
        crate::config_check::receipt::validate_verified_by(&receipt.verified_by)?;
    }
    // And the marker table, for the identical reason in the identical shape
    // (CLOUD-253). Both tables arrived in one commit; CLOUD-242 wired one of
    // them up and nobody checked the sibling, so an empty `token` — which
    // matches every line of every file — still loaded clean. The completeness
    // test below is what stops the next table arriving orphaned the same way.
    under(
        Native::MarkerTableRefused,
        crate::config_check::markers::validate(config.markers_raw()),
    )?;
    // And the action table, where "validated only by the runner" would be worst
    // of all: an action is a command, and a row that loads clean but names no
    // event is a side effect the operator believes is attached and which fires
    // at no moment. Refused at load, so the failure lands on the config rather
    // than as silence at the event.
    if let Some(hook) = &config.hook_raw() {
        crate::config_check::action::validate(&hook.actions)?;
        crate::config_check::handler::validate(&hook.handlers)?;
        crate::config_check::githook::validate(&hook.git)?;
    }
    // And the rule table, which used to be validated only by the runner that
    // happened to evaluate it (CLOUD-48). That was defensible while the tree
    // engine was the only runner; `batten hook` is now a second one, and a
    // malformed `mediated_call` row validated only by `check` is a policy row
    // that loads, matches nothing at the mediation channel, and reads as
    // coverage. `run_rule` still calls `Rule::validate` as defence in depth.
    under(
        Native::RuleTableRefused,
        crate::config_check::rules::validate_in(config.rules_raw(), text, source),
    )?;
    under(
        Native::OutputTableRefused,
        crate::config_check::outputs::validate(config.exec_patterns_raw()),
    )?;
    // The same validator over the second pattern table, and deliberately the
    // same class: both are `OutputPattern`, so an empty id, an empty literal, an
    // empty reason or a duplicate id is malformed in exactly the same way
    // whichever question the table answers. A malformed row here would classify
    // nothing and read as a consumer who declared no classifier at all — the
    // inert-typo shape this call site exists to refuse.
    under(
        Native::VerifyEnvironmentTableRefused,
        crate::config_check::outputs::validate_environment(
            config.verify_environment_patterns_raw(),
        ),
    )?;
    // NO DATE DECIDES A VERDICT (CLOUD-2973): the dated waiver and perf
    // exemption tables and a handler's `expires` are removed from the engine,
    // and a config still carrying one is refused here, naming it.
    under(Native::WaiverTableRefused, refuse_dated_tables(config))?;
    under(
        Native::FactTableRefused,
        crate::facts::validate(config.facts_raw()),
    )?;
    // The cross-table half (CLOUD-859), which needs both lists and so cannot live
    // in either one's own validator: a `named` receipt row over an agent-sourced
    // check is a gate no record can satisfy.
    crate::config_check::rules::validate_keying(config.facts_raw(), config.rules_raw())?;
    under(
        Native::MintTableRefused,
        crate::config_check::mint::validate(config.mints_raw()),
    )?;
    // AFTER the pattern table is validated, because a recorder's `section` names
    // a pattern id and the refusal for a missing one is only honest once the ids
    // are known to be well-formed themselves.
    under(
        Native::RecorderTableRefused,
        crate::config_check::recorder::validate(
            config.recorders_raw(),
            config.programs_raw(),
            &config
                .patterns_raw()
                .iter()
                .map(|pattern| pattern.id.clone())
                .collect(),
        ),
    )?;
    validate_sections(config, grammar)
}

/// Prove the SINGLETON sections well formed — the `Option<T>` tables the census
/// cannot reach, plus the two list tables that follow them.
///
/// # Why the split is here and not somewhere tidier
///
/// It is the smallest cut that keeps `validate_tables` inside the line lint
/// **without reordering a single refusal**. Which fault a multi-fault config
/// reports first is observable output under house style §6, so a split chosen
/// for looks rather than for sequence would have been a silent contract change.
///
/// `every_load_time_validator_refuses_under_a_declared_class` reads this body
/// together with [`validate_tables`]', because the loader is two functions and
/// the predicate is about the loader.
///
/// # Errors
///
/// As [`validate_tables`].
fn validate_sections(config: &Config, grammar: Grammar) -> Result<()> {
    // The verb-written record families (CLOUD-1810). HERE rather than beside the
    // recorder table one function up, and the placement is forced rather than
    // chosen: `validate_tables` sits exactly at its hundred-line cap, so the call
    // had to land in the other half of the loader. `config.rs`'s own census scans
    // both bodies, so the call site is still found and the table is still
    // classified — which is the property that matters, since a table nothing
    // validates is a refusal that cannot fire (CLOUD-253).
    under(
        Native::RecordTableRefused,
        crate::config_check::record::validate(config.records_raw(), config.recorders_raw()),
    )?;
    // `[[forge.query]]` rows (CLOUD-843), AFTER the record table because each
    // row writes a family a `[[record]]` row must declare, and that refusal is
    // only honest once the declarations are known to be well formed. A plain
    // `?` rather than `under(..)`: `[forge]` is a singleton table, which the
    // `Vec<T>` census does not reach, exactly as `[ci]` and `[perf]` below.
    if let Some(forge) = &config.forge_raw() {
        crate::config_check::forge_query::validate(&forge.query, config.records_raw())?;
    }
    // `[budget]` is a table rather than a list, so the census below (which scans
    // `Vec<T>` fields) does not reach it — but the failure it guards against is
    // the same one: a table that parses and gates nothing. A `[budget]` header
    // with no `[budget.instructions]` under it is refused here (CLOUD-50).
    crate::config_check::budget::validate(config.budget_raw().as_ref())?;
    // `[records] budget = 0` would empty the unit store at every lap entry,
    // which is every record re-run for nothing (CLOUD-2979): refused, as a
    // budget that bounds nothing is unset rather than zero.
    if config
        .retention_raw()
        .as_ref()
        .is_some_and(|retention| retention.budget == Some(0))
    {
        return Err(UsageError::raise(
            "[records] budget = 0 empties the unit store on every lap; leave it unset to keep everything",
        ));
    }
    // Same shape, same reason, one table over: a `[refusal]` ceiling nothing can
    // satisfy is refused at load rather than discovered by the first person it
    // fires on.
    crate::config_check::refusal::validate(config.refusal_raw().as_ref())
        .map_err(UsageError::raise)?;
    // Same shape, same reason, one table over: a ceiling nothing can satisfy is
    // refused at load rather than discovered by the first advisory it silences.
    crate::config_check::advisory::validate(config.advisory_raw().as_ref())
        .map_err(UsageError::raise)?;
    // One table over again: a session ceiling nothing can satisfy is refused at
    // load rather than discovered by the first hook it silences.
    crate::config_check::hookcost::validate(config.hook_output_raw().as_ref())
        .map_err(UsageError::raise)?;
    // Validated at parse, like `[[verb]]` and `[[marker]]`: CLOUD-242's lesson
    // is that a table nothing validates is coverage that means nothing.
    if let Some(ci) = &config.ci_raw() {
        ci.validate()?;
    }
    if let Some(defects) = &config.defects_raw() {
        defects.validate()?;
    }
    // Same reason again, and the rows are the kind that decide the wrong thing
    // rather than fail: a malformed `expires` still COMPARES, so a short date
    // lapses a row that has not and the path silently drops to the ordinary
    // threshold. The shell could only refuse the row it happened to reach.
    if let Some(perf) = &config.perf_raw() {
        perf.validate()?;
    }
    // Same reason, sharpened by what this table's values ARE: two floors, each
    // asserting it equals a measured worst lap times a stated factor. That
    // arithmetic is checkable and nothing else checks it, so a floor that
    // disagrees with its own recorded basis would otherwise reach the disk
    // decision looking exactly like a measured one (CLOUD-1030).
    if let Some(prune) = &config.prune_raw() {
        prune.validate()?;
    }
    // Same reason: a `[task] program_root` that names no directory is refused
    // where the error can name the key.
    if let Some(task) = &config.task_raw() {
        task.validate()?;
    }
    // Same reason, plus one specific to this table: every one of its values is a
    // regular expression, and an uncompilable pattern is a rule that silently
    // matches nothing. Refused here, where the error names the key, rather than
    // at the gate, where it would look like a clean commit.
    if let Some(attribution) = &config.attribution_raw() {
        attribution.validate()?;
    }
    // Same reason, and the same specific one: `subject_pattern` is a regular
    // expression, so an uncompilable value is a convention that matches nothing
    // and passes every commit silently.
    if let Some(commit) = &config.commit_raw() {
        commit.validate()?;
    }
    // Same reason again, and here the value being refused is a WRITE TARGET
    // rather than a threshold: every row names a file this engine will rewrite
    // under the caller's home directory. A path that is absolute, or climbs out
    // with `..`, is the one way that write reaches the tracked tree — so it is
    // refused at load, where `config lint` names the key, rather than at the
    // write, where the mutation has already happened (CLOUD-1704).
    if let Some(wiring) = &config.wiring_raw() {
        wiring.validate().map_err(UsageError::raise)?;
    }
    // A census row that counts nothing while reading as covered — a manifest with
    // no command key, an unparseable glob — is refused at load, where the key is
    // named, rather than read as a tree with no shell in it (CLOUD-843).
    if let Some(shell) = config
        .census_raw()
        .as_ref()
        .and_then(|census| census.shell.as_ref())
    {
        shell.validate()?;
    }
    // An `[sbom]` table whose subject or record names could not be a path
    // component would fail at the first write, after a minute of scanning; it is
    // refused at load, where the key is named (CLOUD-843).
    if let Some(sbom) = &config.sbom_raw() {
        sbom.validate()?;
    }
    // `[transcript]` is a table too, so the census does not reach it either; the
    // guarded failure is a `path` key present and blank, which would resolve to
    // the repository root and read as an unparseable transcript (CLOUD-95).
    crate::config_check::transcript::validate(config.transcript_raw().as_ref())?;
    // A step row keying nothing, trusting no tool, or reading a pathspec this
    // build cannot — each a receipt that answers for bytes nobody checked — is
    // refused here, where the row is named (CLOUD-843).
    under(
        Native::StepTableRefused,
        crate::step_table::validate(config.steps_raw()),
    )?;
    // A pin that can never match, a name that owns a cache path twice, an empty
    // required field: each is refused here rather than at fetch time, where the
    // failure would blame the artifact for a typo in this file.
    under(
        Native::ProvisionTableRefused,
        crate::config_check::provision::validate(config.provisions_raw()),
    )?;
    // A row that could never decide, a repair that runs nothing, an id declared
    // twice: each refused here rather than once per session, where the failure
    // would look like a broken container instead of a typo in this file.
    under(
        Native::StartupTableRefused,
        crate::config_check::startup::validate(config.startup_raw()),
    )?;
    // A preset install parameterised and never placed, placed and never
    // parameterised, or given a list it cannot install (CLOUD-2633).
    under(
        Native::StartupTableRefused,
        crate::config_check::startup::validate_installs(config.rules_raw(), config.startup_raw()),
    )?;
    // LAST, after every table validator, so a multi-fault config still reports
    // its table's class first. Working tree only: a config read from a git ref is
    // COMPARED, and a consumer shrinking an over-cap row compares against a base
    // that still holds it — the exemption the rule-id grammar takes (CLOUD-1642).
    if grammar == Grammar::Enforced {
        under(Native::ProseColumnRefused, meter_text(config))?;
    }
    Ok(())
}

/// The serde shapes only an unknown KEY produces, as this parser words them.
///
/// Matched on the rendered message because serde exposes no typed
/// discriminant for them, and that is the bound worth stating: a future
/// `toml`/`serde` bump could reword either string, and this would then silently
/// stop adding the skew reading. The failure direction is the safe one — the
/// parse error still prints in full and nothing is suppressed — but it is a
/// silence, so `config_skew.rs` asserts the wording rather than trusting it.
const UNKNOWN_KEY: [&str; 2] = ["unknown field", "unknown variant"];

/// Whether a rendered parse error is one of the unknown-key shapes.
///
/// Declared ABOVE `config_error`'s doc block rather than between it and the
/// function: extracting it into the gap orphaned that whole block onto this
/// helper and left `config_error` — the function all of it describes —
/// undocumented, which review caught.
fn names_an_unknown_key(rendered: &str) -> bool {
    UNKNOWN_KEY.iter().any(|shape| rendered.contains(shape))
}

/// Report a config parse failure, naming a version skew where one is possible.
///
/// # The defect (CLOUD-1449), measured twice in one session
///
/// A rebase brings `main` forward under a live branch, `batten.toml` grows a key,
/// and the binary built at session start predates it. Serde then reports
/// ``unknown field `link` `` and the message says **invalid config** — so the
/// whole file fails to load, EVERY rule stops evaluating at once, and the agent
/// starts hunting a defect in a file that is exactly right. The remedy is a
/// rebuild and nothing named it.
///
/// # Both readings, because neither is decidable here
///
/// An unknown key is a stale binary or a typo, and this parser cannot tell them
/// apart: it has the key it does not know and nothing else. A message asserting
/// skew would be this same defect wearing the other subject, so the note states
/// both and the parse error's own `path:line` serves either.
///
/// # `min_batten_version` cannot discriminate, and that is CLOUD-366's
///
/// The obvious sharper test — re-read the file permissively and compare its
/// declared floor against this build — does not work and is recorded so the next
/// reader does not re-derive it. That key names the oldest binary that can
/// honour the policy, which is bumped when a config need is BREAKING, not when a
/// column is added: measured here, the floor is `0.0.82` against a `0.0.141`
/// build, so both instances of this defect sit far above it and would be missed.
/// CLOUD-366 is why it cannot name the release that carries a new column.
///
/// Pointer-only (rule 4): the note adds a version and a task name. Every byte of
/// file content in the output is the parser's own error, unchanged.
pub(crate) fn config_error(source: &str, text: &str, err: &toml::de::Error) -> anyhow::Error {
    let rendered = err.to_string();
    // THE SYNTAX PROBE, AND IT RUNS ONLY HERE — ON THE ERROR PATH (CLOUD-1677).
    //
    // `toml::de::Error` is the one type for two very different faults, and the
    // rendering hides it: a missing field and an invalid type both arrive as
    // "TOML parse error at line N, column C", exactly like a stray brace. Reading
    // the message cannot tell them apart, and `names_an_unknown_key` answers a
    // third question again — measured on the `[[fact]]`-with-no-`returns` fixture,
    // which is a SCHEMA fault that renders as a parse error and was classed as
    // unreadable by the message alone.
    //
    // A `Table` parse answers it exactly: if the bytes are well-formed TOML then
    // whatever failed was the SCHEMA over them, and the file still has rows a
    // build can read. This is the probe the comment in `parse_ungated` records as
    // removed for costing a parse on the hot path — it is free here, because
    // nothing reaches this function until a parse has already failed.
    if toml::from_str::<toml::Table>(text).is_err() {
        // CLASSED, AND THE CLASS IS A DISCRIMINATOR RATHER THAN A LABEL. This is
        // the one config fault with no partial function left to preserve — the
        // file is not TOML, so no row is readable and none can be enforced. Every
        // other fault leaves the rest of the file deciding, which is what lets an
        // agent be told to repair the broken part instead of losing the gate
        // surface entirely. `Native::ConfigUnreadable` carries the full argument.
        return UsageError::raise_as(
            crate::error::Native::ConfigUnreadable,
            format!("invalid config {source}: {err}"),
        );
    }
    if !names_an_unknown_key(&rendered) {
        return UsageError::raise(format!("invalid config {source}: {err}"));
    }
    UsageError::raise(format!(
        "invalid config {source}: {err}\n\
         This build is batten {VERSION}, and an unknown key has two readings it \
         cannot tell apart: the config declares a key this build predates — \
         install the engine it pins with `batten engine install` — or the key is \
         a typo. The error \
         above names the line for either.",
    ))
}

/// How many rows may be dropped before the file is refused outright.
///
/// A bound rather than a loop to exhaustion: a config whose every row this build
/// misunderstands is not a newer schema, it is the wrong file, and grinding
/// through it one row at a time would answer "no rules configured" over it —
/// which is the fail-open one layer along.
const UNRESOLVABLE_CEILING: usize = 32;

/// Whether this load failure is an UNKNOWN KEY, rather than a value whose key
/// this build knows and whose content it refuses.
///
/// **The distinction is the whole of the bound, and both directions are
/// defects.** Prune a bad VALUE and `severity = "tree"` becomes a silently
/// dropped rule — which is `rules.rs`'s closed-enum argument being thrown away
/// one layer along, a rule configured, typed and off. Prune nothing and one key
/// from a newer schema still fails the whole file open, which is CLOUD-1428.
///
/// **This reads serde's message, which is a second authority, and the guard for
/// that is a test rather than this sentence.** `serde::de::Error::unknown_field`
/// is the one constructor producing this prefix and `toml` propagates it
/// verbatim, but nothing in the type system holds it there: reworded, this
/// returns `false` for every input and the file fails open again, silently.
/// `an_unknown_key_is_told_apart_from_a_value_this_build_refuses` below and
/// `config_forward_compatible.rs`'s mixed-row case both redden on that change.
///
/// A structural discriminator was looked for first and there is not one.
/// `toml::de::Error` carries no kind, and probing by removing one key at a time
/// cannot tell an unknown key from an OPTIONAL known key holding a bad value:
/// `scope` is exactly that shape, so the probe drops the row that
/// `a_scope_token_in_the_severity_key_is_a_usage_error` requires refused.
fn is_unknown_key(err: &toml::de::Error) -> bool {
    err.message().starts_with("unknown field")
}

/// Whether this binary is BEHIND the config it is failing to read — the
/// structural answer to "bad config, or stale binary?".
///
/// **Today this reads an artifact batten generates for ITSELF, so it answers
/// only in this repository. That is a named gap, not a design** (CLOUD-1572).
/// A consumer has no `schema/batten.schema.json`, gets could-not-look, and the
/// whole-file refusal — and its fail-open — returns for exactly the repositories
/// batten exists to serve.
///
/// **`min_batten_version` was tried as the portable arm and is UNREACHABLE**,
/// which is worth recording so the next author does not rebuild it.
/// [`check_min_version`] refuses a build below the floor at exit `1` before the
/// prune is ever consulted, so a floor above this build never reaches a leniency
/// arm — measured, `./batten.toml requires batten 9999.0.0 or newer`. The floor
/// is also a CLAIM the consumer makes and nothing verifies: gating it needs to
/// know which release introduced which key, and every mechanism that could say
/// so — `removals_unannounced`, [`additions_since`], `floor_owed` — sits behind
/// `run_config_deprecations`'s `git::show` of this repository's own history.
///
/// So the portable fix is a per-release schema the binary can reach without the
/// network and without this repo's git log, which is CLOUD-1572's decision to
/// make rather than this function's to guess.
///
/// **Absent or unreadable is `false`**: could-not-look must not buy the lenient
/// arm. Only a measured disagreement does. Reached only on a load that already
/// failed, so the clean path pays nothing.
fn binary_is_behind_the_config(
    files: &dyn crate::fsio::files::Files,
    source: &str,
    text: &str,
) -> bool {
    behind_by(files, &PROCESS_SCHEMA, source, text)
}

/// [`binary_is_behind_the_config`] over `derivation`, so a case can count what
/// the check derived. The committed schema is read through `files`, the run's
/// filesystem (AU31).
fn behind_by(
    files: &dyn crate::fsio::files::Files,
    derivation: &SchemaDerivation,
    source: &str,
    text: &str,
) -> bool {
    if floor_is_above_this_build(text) {
        return true;
    }
    let Some(root) = Path::new(source).parent() else {
        return false;
    };
    // [`SCHEMA_PATH`], never a second spelling of it. It was hand-joined here
    // for one commit, which is the two-authorities shape: the constant exists
    // precisely because more than one reader needs the location, and a reader
    // that spells its own is the one that keeps working after the constant
    // moves. It is batten's own convention rather than a consumer identifier —
    // the same class as [`CONFIG_FILE`] — so the fix is the constant, not
    // config.
    let at = root.join(SCHEMA_PATH);
    // READ, THEN DERIVE (CLOUD-1876). A tuple evaluates both arms, so this paid
    // a whole-schema derivation to answer `false` for every source with no
    // sibling artifact — which is every consumer tree, every time.
    let Ok(committed) = files.source_text(&at) else {
        return false;
    };
    let Ok(derived) = derivation.schema() else {
        return false;
    };
    committed.trim_end() != derived.trim_end()
}

/// The portable arm: `min_batten_version` above this build's version.
///
/// **No artifact, no network, and nothing this repository is special about** —
/// the binary already carries its own version, and the config already declares
/// which release it needs. That is the whole comparison, and it is why a
/// consumer needs to vendor nothing.
///
/// Read from the raw document rather than a parsed [`Config`], because the parse
/// is what just failed: the question is about a file this build could not fully
/// read. One key off the top-level table, so a row it cannot understand does not
/// prevent the reading.
fn floor_is_above_this_build(text: &str) -> bool {
    toml::from_str::<toml::Table>(text)
        .ok()
        .as_ref()
        .and_then(|table| table.get("min_batten_version"))
        .and_then(toml::Value::as_str)
        .is_some_and(build_is_below)
}

/// Whether this build is below `required`, as a semver comparison.
///
/// **ONE AUTHORITY, read by both callers.** [`check_min_version`] and
/// [`floor_is_above_this_build`] ask the same question of the same two values,
/// and a second spelling of it is free to disagree: a floor written
/// `"1.0.0 "` was above the build to one and parse-failure-shaped to the other,
/// so the loader could report `requires batten X or newer` while the pruning arm
/// read `false` and refused the very rows the report said were dropped.
///
/// An unparseable version on either side is `false` — could-not-look, which
/// `check_min_version` turns into its own named refusal and the pruning arm
/// treats as no evidence of skew.
fn build_is_below(required: &str) -> bool {
    version_is_below(VERSION, required)
}

/// Whether `running` orders below `required` by semver precedence (CLOUD-2906):
/// a dev build (`0.0.221-dev.…`) is below its release floor `0.0.221`, and build
/// metadata is never a floor. An unparsable side answers `false`.
fn version_is_below(running: &str, required: &str) -> bool {
    match (
        crate::version::parse(running),
        crate::version::parse(required),
    ) {
        (Some(running), Some(required)) => crate::version::precedence(&running, &required).is_lt(),
        _ => false,
    }
}

/// Whether this failure is a value naming a VARIANT this build does not have.
///
/// **The forward-compatible half of the same problem, and it was left out of
/// CLOUD-1428's fix because the enum argument reads as settled**: a closed enum
/// is how `rules.rs` refuses a rule that is configured, typed and off, so
/// pruning a bad value looks like throwing that away. Measured twice, the
/// posture it produces is worse than the disease. 2026-09-06 `[[outcome]]`;
/// 2026-09-07 `key = "delta"` on a `[[mint]]` row — each time a NEWER `main`
/// named a variant the provisioned release predates, `deny_unknown_fields`
/// refused the whole document, and the engine did not start. Exit 1 is a Batten
/// FAILURE rather than a denial, so every mediated gate then failed open for the
/// session.
///
/// So the trade is not "one rule off" against "one rule enforced". It is ONE row
/// off and named against EVERY row off and silent, and only the first of those
/// is a posture a reader can act on.
///
/// **It is admitted on a `[[row]]` alone**, which is what keeps the enum
/// argument intact where it bites. A row is one gate: dropping it stops that
/// gate and [`crate::report_unresolvable`] says which. A plain `[section]` is a
/// settings table, and a variant this build cannot read there would silently
/// substitute a default — the caller's arm below never reaches this predicate
/// for that reason.
///
/// Reads serde's message, so it is a second authority for
/// [`is_unknown_key`]'s reason and carries the same guard: a reworded
/// `unknown_variant` makes this return `false` for every input and the file
/// fails closed again, which is the direction a miss must take.
fn is_unknown_variant(err: &toml::de::Error) -> bool {
    err.message().starts_with("unknown variant")
}

/// A TOML table header line, as one of the two spellings.
///
/// The distinction is load-bearing twice over: `[[name]]` is an array element —
/// a droppable ROW — and `[name]` is a plain table, which is not one. Reading
/// them as the same thing is what let an unknown key under `[worktree]` resolve
/// to a `[[verb]]` row further up and delete it, caught in review.
#[derive(Clone, Copy)]
enum Header<'a> {
    /// `[[name]]` — one element of an array of tables.
    Row(&'a str),
    /// `[name]` — a plain table.
    Table(&'a str),
}

impl<'a> Header<'a> {
    /// The declared name, dots and all.
    fn name(self) -> &'a str {
        match self {
            Self::Row(name) | Self::Table(name) => name,
        }
    }

    /// The first dotted segment, which is the top-level table the header lives
    /// under: `provision.env` is part of the `provision` row above it.
    fn root(self) -> &'a str {
        self.name().split('.').next().unwrap_or(self.name())
    }

    /// Whether this header is a `[[name]]` — an array-of-tables element.
    ///
    /// **Dotted or not (CLOUD-1775).** This asked `!name.contains('.')` and so
    /// equated *droppable* with *dotless*, which is true of one dotted shape and
    /// false of the other. `[[hook.handler]]` is an array under a plain table,
    /// addressable as the path `hook.handler` and droppable a row at a time;
    /// `[[provision.env]]` is an array inside the last `[[provision]]` ELEMENT,
    /// where the droppable unit is that element. Conflating them cost the whole
    /// file: `owning_row` declined the handler, so the row arm never ran, and
    /// `drop_key` then looked for a top-level key spelled `hook.handler` and found
    /// `hook`, so the key arm declined too. A `[[hook.handler]]` is where the
    /// stale-binary detector lives, so the first schema addition a running binary
    /// predates unregistered the detector for exactly that staleness.
    ///
    /// Which of the two shapes a dotted row is cannot be read off the header
    /// alone — it is a fact about the DOCUMENT, namely whether the root is itself
    /// an array row — so that question lives in [`owning_row`], which has the text.
    fn is_row(self) -> bool {
        matches!(self, Self::Row(_))
    }
}

/// Read one line as a table header, if it is one.
///
/// **A HEADER IS NOT A LINE THAT EQUALS `[[name]]`, and requiring that was a
/// fail-open.** The first version matched `strip_prefix`/`strip_suffix` on the
/// trimmed line, so an ordinary `[[rule]] # note` — or `[[ rule ]]` — was
/// invisible: the scan saw no header, the prune could not localise the fault,
/// and the whole file was refused at exit `1`, which under this repository's
/// exit contract does not block a mediated call. Measured over the compiled
/// binary, one keystroke apart: `[[rule]] # trailing comment` gave exit 1 and no
/// deny over `rm /`, and deleting only the comment gave exit 0 and the deny.
///
/// So the close bracket is FOUND rather than assumed final: everything after it
/// must be whitespace or a comment, and the name is trimmed.
///
/// A quoted name carrying a dot (`["a.b"]`) still reads as dotted here, which
/// would misclassify it. That bound is left rather than lexed further because
/// `prune_unresolvable`'s exactness guard turns any such mistake into an
/// abandoned prune rather than a wrong blank — the same reason this scan is
/// allowed to be simple at all.
fn header_of(line: &str) -> Option<Header<'_>> {
    let line = line.trim();
    let double = line.starts_with("[[");
    let open = if double {
        2
    } else {
        usize::from(line.starts_with('['))
    };
    if open == 0 {
        return None;
    }
    let closing = if double { "]]" } else { "]" };
    let rest = line.get(open..)?;

    // Find the closing bracket that is not inside a quoted key.
    let bytes = rest.as_bytes();
    let mut at = 0;
    let mut quote: Option<u8> = None;
    let close = loop {
        let byte = *bytes.get(at)?;
        if let Some(open_quote) = quote {
            if byte == b'\\' && open_quote == b'"' {
                at += 2;
                continue;
            }
            if byte == open_quote {
                quote = None;
            }
            at += 1;
        } else if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
            at += 1;
        } else if rest.get(at..)?.starts_with(closing) {
            break at;
        } else {
            at += 1;
        }
    };

    // Only whitespace or a comment may follow the header on its line.
    let after = rest.get(close + closing.len()..)?.trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    let name = rest.get(..close)?.trim();
    if name.is_empty() {
        return None;
    }
    Some(if double {
        Header::Row(name)
    } else {
        Header::Table(name)
    })
}

/// Which string, if any, a scan is inside at a line boundary.
///
/// Only three states can survive a newline: a single-line string and a comment
/// both end at one, so they are consumed within [`scan_line`] and never
/// reported here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lex {
    /// Outside any string.
    Code,
    /// Inside `"""…"""`.
    MultiBasic,
    /// Inside `'''…'''`.
    MultiLiteral,
}

/// Where a scan of the document stands at a line boundary.
///
/// **`depth` is the half `state` cannot see, and leaving it out was a fail-open
/// in its own right.** A value may span lines without being a string at all —
/// an array, an array of inline tables — and every one of those continuation
/// lines begins in [`Lex::Code`]. Read as structure they are catastrophic in
/// both directions: `key_extent` stopped at the first later line containing an
/// `=`, so a multi-line array of inline tables was cut in half and the prune
/// abandoned (a droppable key becoming a refused file, which is the fail-open
/// CLOUD-1428 exists to remove); and `headers` read a line spelled `[2]` inside
/// a nested array as a `[2]` TABLE, which relocates every span after it.
///
/// Counting `[`/`{` outside a string is the whole of the repair: structure —
/// a header, or the start of another key — can only begin at depth zero.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cursor {
    /// The string state the next line opens in.
    state: Lex,
    /// How many `[` and `{` are open, counted outside strings and comments.
    depth: usize,
}

impl Cursor {
    /// The scan's state at the first byte of a document.
    const START: Self = Self {
        state: Lex::Code,
        depth: 0,
    };

    /// Whether a line beginning here is document structure rather than the
    /// continuation of a value.
    const fn is_structural(self) -> bool {
        matches!(self.state, Lex::Code) && self.depth == 0
    }
}

/// Index just past a single-line basic string that opened at `at`.
fn skip_basic(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() {
        if bytes[at] == b'\\' {
            at += 2;
        } else if bytes[at] == b'"' {
            return at + 1;
        } else {
            at += 1;
        }
    }
    at
}

/// Index just past a single-line literal string that opened at `at`.
///
/// A literal string processes no escapes, which is the whole of the difference.
fn skip_literal(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() {
        if bytes[at] == b'\'' {
            return at + 1;
        }
        at += 1;
    }
    at
}

/// Advance the scan across one line, returning the state at its end.
///
/// **A SINGLE-LINE STRING IS CONSUMED, and skipping that is what made the
/// previous version catastrophic.** It toggled on any `"""`/`'''` byte-triple
/// wherever it appeared, so `batten.toml:4383` — `pattern = "run = '''"`, a
/// perfectly ordinary row — opened a literal-string state that never closed.
/// Every header after it went unseen, an unknown key anywhere past it resolved
/// to the last row before it, `row_end` returned the end of the file, and the
/// prune blanked 349 KB: 646 sections, the whole `[[verdict]]` registry, and
/// `[attribution]`'s `identity_deny` among them, while reporting exactly one
/// dropped row. That is CLOUD-1428's fail-open arriving through its own fix.
fn scan_line(line: &str, cursor: Cursor) -> Cursor {
    let bytes = line.as_bytes();
    let Cursor {
        mut state,
        mut depth,
    } = cursor;
    let mut at = 0;
    while at < bytes.len() {
        match state {
            Lex::Code => {
                if bytes[at] == b'#' {
                    // A comment runs to the newline, and nothing in it is a
                    // delimiter — a bracket included, which is why this returns
                    // the depth it arrived with rather than the one a scan of
                    // the comment's text would produce.
                    return Cursor {
                        state: Lex::Code,
                        depth,
                    };
                } else if bytes[at..].starts_with(b"\"\"\"") {
                    state = Lex::MultiBasic;
                    at += 3;
                } else if bytes[at..].starts_with(b"'''") {
                    state = Lex::MultiLiteral;
                    at += 3;
                } else if bytes[at] == b'"' {
                    at = skip_basic(bytes, at + 1);
                } else if bytes[at] == b'\'' {
                    at = skip_literal(bytes, at + 1);
                } else if bytes[at] == b'[' || bytes[at] == b'{' {
                    depth += 1;
                    at += 1;
                } else if bytes[at] == b']' || bytes[at] == b'}' {
                    // Saturating rather than checked: a stray closer is
                    // malformed TOML, which the parser refuses on its own, and
                    // this scan must not panic on input it is only measuring.
                    depth = depth.saturating_sub(1);
                    at += 1;
                } else {
                    at += 1;
                }
            }
            Lex::MultiBasic => {
                if bytes[at] == b'\\' {
                    at += 2;
                } else if bytes[at..].starts_with(b"\"\"\"") {
                    state = Lex::Code;
                    at += 3;
                } else {
                    at += 1;
                }
            }
            Lex::MultiLiteral => {
                if bytes[at..].starts_with(b"'''") {
                    state = Lex::Code;
                    at += 3;
                } else {
                    at += 1;
                }
            }
        }
    }
    Cursor { state, depth }
}

/// Every header in `text`, as `(byte offset of its line, header)`.
///
/// **A LINE INSIDE A MULTI-LINE STRING IS NOT A HEADER**, and reading it as one
/// is the defect review caught here. A `reason = """…"""` whose body contains a
/// line spelled `[[rule]]` made this treat that line as a section boundary: the
/// prune then blanked from the wrong offset, corrupting the document and
/// emitting a fabricated `invalid multi-line basic string` at a line the
/// author's file does not have. `batten.toml` in this repository carries 363
/// multi-line `reason` strings, so the case is the common one rather than an
/// exotic input.
///
/// **This lexes ONE thing — where a line begins — and never a value.** That is
/// what keeps it from being the second authority `.claude/rules/policy-modules.md`
/// refuses: no key, no value and no type is read here; `toml::from_str` remains
/// the only thing that interprets the document.
///
/// **AND IT IS NOT TRUSTED.** A lexer is exactly the kind of thing that is
/// subtly wrong — this one already was, catastrophically — so
/// `prune_unresolvable` does not rely on it being right. Every blank is checked
/// against the PARSER: the result must equal the original table with exactly
/// the named row removed, or the prune is abandoned whole. That guard is what
/// makes this safe, and the previous one — "does the result still parse" — was
/// not, because truncating a document to a section boundary leaves valid TOML.
fn headers(text: &str) -> impl Iterator<Item = (usize, Header<'_>)> {
    lines_in_code(text).filter_map(|(at, line)| header_of(line).map(|header| (at, header)))
}

/// Every line that BEGINS document structure, as `(byte offset, line)`.
///
/// The shared reading behind `headers` and `key_extent`: a line continuing a
/// value — a multi-line string, an array, an array of inline tables — is not
/// structure, and both callers would otherwise have to re-derive that
/// separately, which is the second-authority shape this module already refuses
/// for parsing.
///
/// **Both halves of [`Cursor`] are load-bearing and each was missing once.**
/// The string half is CLOUD-1428's `pattern = "run = '''"` incident; the
/// bracket half is review's, where `key_extent` cut a multi-line array at its
/// first element containing an `=`. Filtering here rather than at each caller
/// is what keeps the two from disagreeing about which lines exist.
fn lines_in_code(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let base = text.as_ptr() as usize;
    let mut cursor = Cursor::START;
    text.lines().filter_map(move |line| {
        // `lines()` yields subslices of `text`, so the offset is exact and no
        // second scan can disagree with it.
        let at = line.as_ptr() as usize - base;
        let began = cursor;
        cursor = scan_line(line, cursor);
        began.is_structural().then_some((at, line))
    })
}

/// The table a key at `at` belongs to, as `(name, its header)`.
///
/// `None` for a key on the top-level table, which has no header to name.
fn owning_table(text: &str, at: usize) -> Option<(String, Header<'_>)> {
    headers(text)
        .take_while(|(offset, _)| *offset <= at)
        .last()
        .map(|(_, header)| (header.name().to_owned(), header))
}

/// The half-open byte range of the key-value pair whose key starts at `at`.
///
/// It runs to the next line that begins STRUCTURE — [`lines_in_code`]'s reading
/// — and opens either a header or another key. So a value spread over several
/// lines travels with its key rather than being cut in half, whether it is a
/// `"""` block, an array, or an array of inline tables.
///
/// **The bracket half of that reading is what makes the `=` test safe, and this
/// doc claimed the property before anything held it.** Left to the string state
/// alone, an element spelled `{ id = "x" }` or `"a = b"` on its own line is a
/// line beginning in code that contains an `=`, so the extent ended INSIDE the
/// value. The blank then left TOML the parser reads as a different table,
/// `prune_unresolvable`'s exactness guard abandoned the prune, and the whole
/// file was refused at exit `1` — the fail-open this change exists to remove,
/// arriving through its own fix for the second time.
fn key_extent(text: &str, at: usize) -> (usize, usize) {
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let end = lines_in_code(text)
        .find(|(offset, line)| {
            *offset > start && {
                let trimmed = line.trim();
                !trimmed.is_empty()
                    && !trimmed.starts_with('#')
                    && (header_of(line).is_some() || trimmed.contains('='))
            }
        })
        .map_or(text.len(), |(offset, _)| offset);
    (start, end)
}

/// Find the array-of-tables row containing `at`, as
/// `(section, index, byte offset of the row's header line)`.
///
/// Scans back over headers so a span inside a nested `[[provision.env]]` or
/// `[provision.env]` resolves to the `[[provision]]` row that owns it — the row
/// is the unit that can be dropped, and a nested table is not one.
///
/// `None` when the span is not inside such a row: a key on the top-level table,
/// or inside a plain `[section]`, or under a dotted header whose own root is not
/// an array row. Those are not droppable and keep the hard refusal, which is
/// what stops this from degrading into "load whatever parses".
///
/// **`text` must be the ORIGINAL source**, not a partly-pruned copy: the index
/// counts this section's rows as the author wrote them, so two rows dropped in
/// one load still report distinct pointers. Reading it off the working copy is
/// how two `[[verb]]` rows both reported `#0`, caught in review.
/// Walk a dotted path of plain tables, from `table` down.
///
/// `None` the moment a segment is missing or is not a table, which is the
/// fail-closed direction: the caller abandons the drop rather than guessing
/// where the row it is charging actually lives.
fn table_at<'a>(table: &'a mut toml::Table, path: &str) -> Option<&'a mut toml::Table> {
    let mut at = table;
    for segment in path.split('.') {
        at = at.get_mut(segment)?.as_table_mut()?;
    }
    Some(at)
}

/// Remove every table along `path` that the drop above left empty, root-ward.
///
/// A file whose only `hook` headers were `[[hook.handler]]` rows parses, once
/// they are all blanked, to a document with no `hook` key at all — not to
/// `hook = {}`. So the husk goes too, and its own holder is asked the same
/// question in turn. Leaving one behind would fail [`prune_unresolvable`]'s
/// exactness guard and abandon a prune that was otherwise right.
///
/// It stops at the first table that is NOT empty, which is the whole of its
/// caution: a section that still holds something the author wrote is never
/// removed because a sibling array emptied.
fn drop_empty_ancestors(table: &mut toml::Table, path: Option<&str>) {
    let mut path = path;
    while let Some(above) = path {
        let (next, key) = above
            .rsplit_once('.')
            .map_or((None, above), |(next, key)| (Some(next), key));
        let emptied = match next {
            Some(next) => table_at(table, next),
            None => Some(&mut *table),
        }
        .filter(|holder| {
            holder
                .get(key)
                .and_then(toml::Value::as_table)
                .is_some_and(toml::Table::is_empty)
        });
        let Some(emptied) = emptied else { break };
        emptied.remove(key);
        path = next;
    }
}

/// Whether `header` names a row that can be addressed — and therefore dropped —
/// as a path from the top-level table.
///
/// A dotless `[[name]]` always can. A dotted one can only when its root is NOT
/// itself an array row in this document: `[[hook.handler]]` sits under a plain
/// `hook` table and is reachable as `hook.handler`, while `[[provision.env]]`
/// sits inside whichever `[[provision]]` ELEMENT precedes it, and no path from
/// the root names it — the element that holds it is the unit, which is what the
/// caller's walk resolves to.
///
/// **The answer is a property of the document, not of the header**, which is why
/// [`Header::is_row`] cannot decide it. It is also the fail-closed direction: a
/// root that is a row anywhere makes the dotted header un-droppable and the
/// caller falls back to the owning element, so a misread here costs a wider unit
/// rather than a wrong blank.
fn addressable_row(text: &str, header: Header<'_>) -> bool {
    if !header.is_row() {
        return false;
    }
    if !header.name().contains('.') {
        return true;
    }
    !nests_in_a_row(text, header.root())
}

/// Whether `root` is itself declared as an array-of-tables anywhere in `text`.
fn nests_in_a_row(text: &str, root: &str) -> bool {
    headers(text).any(|(_, other)| other.is_row() && other.name() == root)
}

fn owning_row(text: &str, at: usize) -> Option<(String, usize, usize)> {
    // The nearest header at or before `at`, then back through any dotted
    // headers it nests under.
    let mut want: Option<&str> = None;
    let mut found: Option<(usize, &str)> = None;
    for (offset, header) in headers(text).collect::<Vec<_>>().into_iter().rev() {
        if offset > at {
            continue;
        }
        if addressable_row(text, header) && want.is_none_or(|root| root == header.name()) {
            found = Some((offset, header.name()));
            break;
        }
        // A dotless plain `[section]` owns everything after it until the next
        // header, and is not droppable — so a key under one is refused rather
        // than charged to some earlier row.
        if !header.name().contains('.') {
            return None;
        }
        // A dotted header nests under its root; keep looking for that root's
        // own array row, and accept nothing else.
        want = Some(header.root());
    }
    let (offset, section) = found?;
    let index = headers(text)
        .filter(|(at, header)| *at <= offset && header.is_row() && header.name() == section)
        .count()
        .checked_sub(1)?;
    Some((section.to_owned(), index, offset))
}

/// Where the row whose header starts at `at` ends, as a byte offset.
///
/// A row runs to the next header that is not part of it: any dotless header, or
/// a dotted one rooted elsewhere. `[[provision.env]]` after a `[[provision]]`
/// row belongs to it; `[worktree]` does not.
fn row_end(text: &str, at: usize, section: &str) -> usize {
    headers(text)
        .find(|(offset, header)| {
            *offset > at && (!header.name().contains('.') || header.root() != section)
        })
        .map_or(text.len(), |(offset, _)| offset)
}

/// Blank `text[at..end]` in place, preserving newlines AND byte length.
///
/// **The byte length is the whole point.** Every later parse error's span, and
/// every span the `lint` module's located view recovers, is an offset into this
/// string — so a prune that changed lengths would report a line that is not the
/// one the reader has to edit. The first version re-serialised the whole
/// document through `toml::to_string`, which sorts keys and strips comments:
/// measured in review, `[worktree]` on line 11 was reported as `line 4`.
fn blank(text: &mut String, at: usize, end: usize) {
    let blanked: String = text[at..end]
        .chars()
        .flat_map(|ch| {
            if ch == '\n' || ch == '\r' {
                vec![ch]
            } else {
                vec![' '; ch.len_utf8()]
            }
        })
        .collect();
    text.replace_range(at..end, &blanked);
}

/// The `id` a row declares, if it declares one.
///
/// Read through the one parser rather than by scanning for `id = `: the row's
/// body is valid TOML on its own once its header line is gone, so this is the
/// same authority the loader uses rather than a second reading of the same
/// bytes.
fn row_id(body: &str) -> Option<String> {
    let after_header = body.split_once('\n').map_or("", |(_, rest)| rest);
    toml::from_str::<toml::Table>(after_header)
        .ok()?
        .get("id")?
        .as_str()
        .map(ToOwned::to_owned)
}

/// What [`prune_unresolvable`] made of a document.
struct Prune<T> {
    /// The document with every dropped part blanked, offsets preserved. Equal
    /// to the source when nothing was dropped.
    text: String,
    /// What was dropped, in the order the loop reached it.
    dropped: Vec<Unresolvable>,
    /// What `text` deserialized to on the iteration that ENDED the loop.
    ///
    /// **`Some` only when the document finally loaded**, which is what makes it
    /// safe for the caller to skip its own parse: every other exit leaves this
    /// `None`, and the caller then parses `text` so the error it raises is the
    /// parser's own rather than one this module worded.
    config: Option<T>,
}

impl<T> Prune<T> {
    /// Nothing was dropped and nothing could be — the caller's refusal stands.
    fn refused(source: &str) -> Self {
        Self {
            text: source.to_owned(),
            dropped: Vec::new(),
            config: None,
        }
    }
}

/// What [`drop_key`] concluded about one unknown key in a plain `[section]`.
///
/// Three outcomes rather than an `Option`, because the two failures are not the
/// same fault and the caller must not conflate them: `Declined` means this
/// granularity does not apply and the file keeps its hard refusal, while
/// `Abandoned` means the scan and the parser disagree — the whole prune is
/// thrown away rather than a document nobody checked being handed on.
enum KeyDrop {
    /// Not this arm's business.
    Declined,
    /// The blank did not produce the table it should have.
    Abandoned,
    /// The blanked document, what it parses to, and the pointer to report.
    Dropped {
        /// The document with the key's bytes blanked, offsets preserved.
        candidate: String,
        /// What `candidate` parses to — carried so the caller never re-parses.
        after: toml::Table,
        /// The pointer naming the setting that is now on its default.
        row: Unresolvable,
    },
}

/// Drop ONE KEY out of a plain `[section]`, so the rest of the table applies.
///
/// **This arm is what the row arm below could not reach.** Measured 2026-09-06:
/// `[capture]` on `main` grew `inline_max_bytes`, every released binary predated
/// it, and the whole file failed to load — so every mediated gate failed open
/// and no container could start for a day. That key is not in a `[[row]]`, so
/// the granularity that repairs it is the key.
///
/// The two granularities differ because the units differ. A `[[row]]` is ONE
/// GATE: a key it cannot read could change what that gate enforces, so the
/// honest move is to stop enforcing it and say so. A `[section]` is a SETTINGS
/// TABLE: an unknown key there is a setting this build does not have, so the
/// honest move is to run on the build's own default and say so. Dropping the
/// whole `[capture]` table instead would switch off a feature the file plainly
/// wants, which is worse than the disease.
///
/// Extracted from [`prune_unresolvable`] rather than inlined: the loop is the
/// thing a reader comes to that function for, and two granularities written out
/// in sequence is what pushed it past the line limit.
fn drop_key(
    source: &str,
    text: &str,
    current: &toml::Table,
    span: std::ops::Range<usize>,
    blank: Blank,
) -> KeyDrop {
    let (at, end) = key_extent(source, span.start);
    // A span already blanked cannot be the cause of a new error, so seeing one
    // means the loop is not converging. Decline rather than spin.
    if text
        .get(at..end)
        .is_none_or(|bytes| bytes.trim().is_empty())
    {
        return KeyDrop::Declined;
    }
    // A NAMED TABLE ONLY — the TOP-LEVEL table keeps the hard refusal, and that
    // is a landed decision rather than an omission.
    // `a_present_but_invalid_authority_is_still_a_usage_error` states it:
    // invalidity must never select the defaults, because the operator wrote a
    // file and answering with the engine's own rules would report green over
    // rules they wrote. Top level is also where `version` and
    // `min_batten_version` live — the keys that decide how the rest is read —
    // and an unknown one there is far likelier a typo than a newer schema,
    // which is the discrimination this arm cannot make and the floor can.
    let Some((name, header)) = owning_table(source, span.start) else {
        return KeyDrop::Declined;
    };
    // A key under a `[[row]]` header that `owning_row` declined for some other
    // reason is not this arm's business: dropping one key out of a row would
    // leave that row enforcing something nobody wrote.
    //
    // DOTTED OR NOT (CLOUD-1775). This guard read `is_row` when that predicate
    // meant *dotless* row, so a key inside a `[[hook.handler]]` reached the
    // paragraph below and asked the top-level table for a key spelled
    // `hook.handler` — which decided nothing, since the answer was `Declined`
    // either way. It is a guard rather than an accident now: the row arm owns
    // every `[[name]]`, and key granularity never reaches one.
    if header.is_row() {
        return KeyDrop::Declined;
    }
    let key = source
        .get(span.start..span.end)
        .map_or_default(str::trim)
        .to_owned();
    if key.is_empty() {
        return KeyDrop::Declined;
    }

    // THE SAME EXACT GUARD THE ROW ARM USES. The blanked document must parse to
    // this table minus precisely that key — a scan that took the wrong bytes is
    // abandoned whole rather than trusted.
    let mut expected = current.clone();
    let removed = expected
        .get_mut(name.as_str())
        .and_then(toml::Value::as_table_mut)
        .is_some_and(|values| values.remove(&key).is_some());
    if !removed {
        return KeyDrop::Declined;
    }
    let mut candidate = text.to_owned();
    blank(&mut candidate, at, end);
    match toml::from_str::<toml::Table>(&candidate) {
        Ok(after) if after == expected => KeyDrop::Dropped {
            candidate,
            after,
            row: Unresolvable {
                section: name,
                unit: Unit::Key(key),
            },
        },
        _ => KeyDrop::Abandoned,
    }
}

/// Drop the rows this build cannot resolve, keeping every row it can.
///
/// **The closed enums and `deny_unknown_fields` are right and stay** — an
/// unknown variant must not resolve to undefined, because Rego reads undefined
/// as *does not hold* and that is a rule configured, typed and silently off.
/// What was wrong is the GRANULARITY: that argument is about one row
/// under-enforcing, and it was applied to the whole file, where it produces the
/// strictly worse outcome the same reasoning is trying to prevent. Measured
/// twice, 2026-09-04 and 2026-09-05: one unknown key switched off the
/// protected-path gate, the verb table, every shape row and the rest at once,
/// because `batten hook` cannot resolve a rule set and the mediated path fails
/// open at exit `1` (CLOUD-1428).
///
/// Malformed TOML is untouched and still refused — a file that is not TOML is a
/// different fault from a well-formed row naming a key from a newer schema, and
/// collapsing the two is what produced the defect.
/// **The loop stays in the TEXT domain, and that is not incidental.** Only
/// `toml::from_str` carries a span; `Config::deserialize` over an already-parsed
/// `toml::Table` reports the same unknown field with `span() == None`, so a
/// prune driven off the table has nothing to locate and drops nothing. Measured
/// while writing this — the first version pruned from the table, found no span,
/// and failed exactly as before.
///
/// **A dropped row is BLANKED rather than removed, and every offset in the
/// returned text is therefore still the source's own.** Three defects came out
/// of the version that re-serialised instead, all found in one review: a
/// refusal after a prune named a line that did not exist in the user's file,
/// two id-less rows both reported as `#0`, and the `lint` module's located view
/// — which pairs raw spans against parsed rows by position — silently stopped
/// reporting an expired waiver. Preserving offsets is what makes all three
/// unwritable rather than each separately guarded.
///
/// **Generic over the TARGET schema, which is what closes the second file in
/// the §8 chain** (review's finding). `batten.local.toml` deserializes into
/// [`OverrideConfig`], which carries `deny_unknown_fields` for its own good
/// reason — the override surface is deliberately narrow — but that made one key
/// from a newer schema fail the whole resolution at exit `1`, and on the
/// mediated path exit `1` is every gate off. Same class, same outcome, one
/// layer along; the target type is the only thing that differed, so it is a
/// parameter rather than a second copy of this loop.
///
/// # What a skew window costs per call, measured
///
/// The clean path never enters here, so the price is paid only while a config
/// is ahead of its binary — but it is paid on EVERY mediated call for as long
/// as that lasts, and the mediated budget is ~100 ms. Review priced it as a
/// risk; this is the number. Measured on this container, release binary, over
/// this repository's own 583 KB authority with one unknown key in a plain
/// `[section]`, 60 calls per arm, three paired repetitions:
///
/// | arm              | mean per call    |
/// | ---------------- | ---------------- |
/// | clean, no prune  | 20.8–22.1 ms     |
/// | one dropped key  | 45.7–46.2 ms     |
///
/// So a skew window roughly doubles config load, at ~46 ms against a ~100 ms
/// budget. Inside it, and the window is bounded by the release that raises
/// `min_batten_version` — which is exactly what
/// [`crate::report_unresolvable`]'s note asks for on every call it costs.
///
/// **One redundant parse was removed and the rest are load-bearing.** The
/// loop's last iteration deserializes `T` from `text` SUCCESSFULLY — that is
/// how it terminates — and the caller then threw that away and parsed the same
/// 583 KB again; `config` below is that value handed back instead. What remains
/// is two `toml::Table` parses, one the baseline the exactness guard compares
/// against and one the blanked document it checks. Removing either means
/// trusting the scan, which `headers`' own doc refuses and which cost 646
/// silently vanished sections the one time it was tried. Bring a number over
/// the budget and this moves.
fn prune_unresolvable<T: serde::de::DeserializeOwned>(source: &str, behind: bool) -> Prune<T> {
    prune_with(source, behind, blank)
}

/// How a prune blanks one unit: [`blank`], in every caller but the suite.
///
/// **THE SEAM THE EXACTNESS GUARDS ARE TESTED THROUGH.** Both guards exist for
/// a scan that chose the wrong bytes, and no input this scanner reads produces
/// one — so the only way to show a guard refusing is to hand the loop a blank
/// that desynchronises, as the one that once truncated 646 sections did.
type Blank = fn(&mut String, usize, usize);

/// [`prune_unresolvable`], blanking with `blank`.
fn prune_with<T: serde::de::DeserializeOwned>(
    source: &str,
    behind: bool,
    blank: Blank,
) -> Prune<T> {
    // The parser's own reading of the document, carried across the loop so each
    // blank can be checked against what removing the row SHOULD produce.
    let Ok(mut current) = toml::from_str::<toml::Table>(source) else {
        return Prune::refused(source);
    };
    let mut text = source.to_owned();
    let mut dropped = Vec::new();
    let mut config = None;
    while dropped.len() < UNRESOLVABLE_CEILING {
        let err = match toml::from_str::<T>(&text) {
            // THE DOCUMENT NOW LOADS, and this is the only exit that has a
            // value to hand back. Every `break` below leaves `config` as `None`,
            // which is the caller's signal to raise the error it would have
            // raised anyway.
            Ok(parsed) => {
                config = Some(parsed);
                break;
            }
            Err(err) => err,
        };
        // THE TWO FAULTS THIS DROPS FOR. A missing required key or a wrong type
        // is still a value this build's schema has an opinion about, and that
        // opinion is the refusal.
        //
        // An unknown VARIANT is admitted on a `[[row]]` ALONE — see
        // [`is_unknown_variant`] for the measurement, and note the ordering
        // below: the `[section]` arm is reached only through `is_unknown_key`,
        // so a variant in a settings table still refuses the file rather than
        // silently running on a default this build happens to have.
        // A VARIANT IS ADMITTED ONLY WHERE THE SCHEMAS DISAGREE. `behind` is
        // what separates a typo from schema skew; without it this arm would
        // drop a mistyped `severity` and leave a rule configured, typed and off.
        let variant = behind && is_unknown_variant(&err);
        if !is_unknown_key(&err) && !variant {
            break;
        }
        let Some(span) = err.span() else {
            break;
        };
        if variant && owning_row(source, span.start).is_none() {
            break;
        }

        // A KEY IN A PLAIN `[section]` COSTS THE KEY, and this arm is what the
        // row arm below could not reach. Measured 2026-09-06: `[capture]` on
        // `main` grew `inline_max_bytes`, every released binary predated it, and
        // the whole file failed to load — so every mediated gate failed open and
        // no container could start for a day. That key is not in a `[[row]]`, so
        // the granularity that repairs it is the key.
        //
        // The two granularities differ because the units differ. A `[[row]]` is
        // ONE GATE: a key it cannot read could change what that gate enforces,
        // so the honest move is to stop enforcing it and say so. A `[section]`
        // is a SETTINGS TABLE: an unknown key there is a setting this build does
        // not have, so the honest move is to run on the build's own default and
        // say so. Dropping the whole `[capture]` table instead would switch off
        // a feature the file plainly wants, which is worse than the disease.
        if !variant && owning_row(source, span.start).is_none() {
            match drop_key(source, &text, &current, span, blank) {
                KeyDrop::Declined => break,
                KeyDrop::Abandoned => return Prune::refused(source),
                KeyDrop::Dropped {
                    candidate,
                    after,
                    row,
                } => {
                    text = candidate;
                    current = after;
                    dropped.push(row);
                    continue;
                }
            }
        }

        // Located against the SOURCE, which the blanking above keeps aligned
        // with `text` byte for byte, so the index is the row's own ordinal in
        // the file the author wrote.
        let Some((section, index, at)) = owning_row(source, span.start) else {
            break;
        };
        let end = row_end(source, at, &section);
        // A row already blanked cannot be the cause of a new error, so seeing
        // one means the loop is not converging. Stop rather than spin: the
        // refusal that follows is a better answer than 32 blanked rows.
        if text[at..end].trim().is_empty() {
            break;
        }
        let id = row_id(&source[at..end]);

        // WHAT REMOVING THIS ROW MUST PRODUCE, computed by the PARSER rather
        // than by the scan. `index` is the row's ordinal in the SOURCE, which is
        // what a reader is given and what `lint` filters on; earlier drops have
        // shifted the live array, so the position in `current` is that ordinal
        // less the drops from this section that precede it.
        let shift = dropped
            .iter()
            .filter(|row: &&Unresolvable| {
                // NEVER EQUAL: a dropped row is blanked and cannot fault
                // again, so "before this one" is the whole question.
                row.section == section && row.row_index().is_some_and(|at| (..index).contains(&at))
            })
            .count();
        let mut expected = current.clone();
        // A SECTION IS A PATH, NOT A KEY (CLOUD-1775). `hook.handler` is a key
        // `handler` inside the table `hook`; asking the top-level table for it
        // finds nothing, which is half of why the handler rows fell through both
        // granularities. A dotless section still resolves in one step, so this is
        // the same lookup for every row that already worked.
        let (holder_path, leaf) = section
            .rsplit_once('.')
            .map_or((None, section.as_str()), |(holder, leaf)| {
                (Some(holder), leaf)
            });
        let Some(holder) = (match holder_path {
            Some(path) => table_at(&mut expected, path),
            None => Some(&mut expected),
        }) else {
            break;
        };
        let Some(rows) = holder.get_mut(leaf).and_then(toml::Value::as_array_mut) else {
            break;
        };
        let Some(position) = index
            .checked_sub(shift)
            .filter(|at| rows.get(*at).is_some())
        else {
            break;
        };
        rows.remove(position);
        // A section whose last row goes leaves no header at all, so the parsed
        // document loses the key rather than keeping an empty array.
        //
        // Under a DOTTED section that reaches one table further (CLOUD-1775): a
        // file whose only `hook` headers were `[[hook.handler]]` rows parses,
        // once they are all blanked, to a document with no `hook` key at all —
        // not to `hook = {}`. So an emptied holder is removed from ITS holder in
        // turn, up to the root. Leaving the husk behind would fail this loop's
        // own exactness guard and abandon a prune that was otherwise right.
        if rows.is_empty() {
            holder.remove(leaf);
            drop_empty_ancestors(&mut expected, holder_path);
        }

        let mut candidate = text.clone();
        blank(&mut candidate, at, end);

        // THE GUARD, AND IT IS EXACT. The blanked document must parse to the
        // table this loop already holds, minus precisely the row being dropped
        // — anything else means the scan chose the wrong bytes, and the prune is
        // abandoned whole rather than trusted.
        //
        // **The previous guard was "does the result still parse", and it was
        // worthless.** A desynchronised scan made `row_end` return the end of
        // the file, so blanking TRUNCATED the document at a section boundary —
        // which is perfectly valid TOML. It passed while 646 sections vanished,
        // including the `[[verdict]]` registry and `[attribution]`'s
        // `identity_deny`, with one dropped row reported. A guard that a
        // catastrophic failure satisfies is worse than none, because it is also
        // an argument for not looking further.
        match toml::from_str::<toml::Table>(&candidate) {
            Ok(after) if after == expected => {}
            _ => return Prune::refused(source),
        }

        text = candidate;
        current = expected;
        dropped.push(Unresolvable {
            section,
            unit: Unit::Row { id, index },
        });
    }
    Prune {
        text,
        dropped,
        config,
    }
}

/// Whether this build's rule-id grammar is a verdict on the config being read.
///
/// [`parse_base`] reads a config from a git REF, and the reason it exists is
/// version skew between that ref and this build (CLOUD-1638). A rule id that
/// predates the grammar is skew of exactly the shape [`RETIRED_KEYS`] already
/// answers: enforcing it there would make ADOPTING the grammar unlandable,
/// since the base of every comparison is the revision before the adoption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grammar {
    /// The working tree's own authority: the grammar is a verdict.
    Enforced,
    /// A config read from a ref, to be compared rather than judged.
    Skewed,
}

fn parse_ungated(cache: &ParseCache, text: &str, source: &str) -> Result<Config> {
    parse_ungated_with(cache, text, source, Grammar::Enforced)
}

/// [`parse_ungated`], answered from the last success when the bytes and the
/// source are the ones it parsed.
///
/// ONE ADJUDICATION PARSED THE SAME AUTHORITY THREE TIMES (CLOUD-2103):
/// `resolve` loads it twice and `epoch::authority` once more, each a full
/// deserialize and every load-time validator over 583 KB. Under callgrind that
/// was 435M of a 1,481M-instruction `adjudicate`. The result is a pure function
/// of `(text, source)` — the parse reads no environment and no file, and the one
/// load-time report, [`check_min_version`]'s, stays outside so it is still made
/// on every load. Only a success is kept: a refusal is re-derived, so its
/// message is never a stale one.
fn parse_remembered(
    cache: &ParseCache,
    text: &str,
    source: &str,
) -> Result<std::sync::Arc<Config>> {
    parse_remembered_with(
        cache,
        text,
        source,
        cache.state.on.load(std::sync::atomic::Ordering::Relaxed),
    )
}

/// [`parse_remembered`] with the on-disk parse cache switched by `persist`, so a
/// case can switch it without the process-wide flag every other case reads.
fn parse_remembered_with(
    cache: &ParseCache,
    text: &str,
    source: &str,
    persist: bool,
) -> Result<std::sync::Arc<Config>> {
    if let Some(config) = remembered(cache, text, source) {
        return Ok(config);
    }
    let persisted = persist.then(|| {
        (
            parse_cache_path(cache, source),
            parse_cache_key(cache, text, source),
        )
    });
    let cached = persisted.as_ref().and_then(|(path, key)| {
        path.as_deref()
            .and_then(|path| read_cached_parse(cache, path, key))
    });
    let config = if let Some(config) = cached {
        config
    } else {
        let config = parse_ungated(cache, text, source)?;
        // ONLY A WHOLE PARSE IS STORED. `unresolvable` is `#[serde(skip)]`, so
        // an entry for an authority with a row this build cannot read would come
        // back with that list empty and the "enforces nothing" report silent
        // (code review of CLOUD-2315). Such an authority re-parses every call.
        if config.unresolvable_raw().is_empty()
            && let Some((Some(path), key)) = &persisted
        {
            write_cached_parse(cache, path, key, &config);
        }
        config
    };
    let config = std::sync::Arc::new(config);
    remember(cache, text, source, std::sync::Arc::clone(&config));
    Ok(config)
}

/// The last success, keyed by the bytes and the CANONICAL source (CLOUD-2315):
/// the hook's prologue reads the authority by its absolute path and the resolve
/// by `./batten.toml`, and keyed on the spelling the two missed each other and
/// decoded the same 583 KB authority twice in one call.
///
/// The bytes enter by their BLAKE3, which names them as the bytes would
/// (2026-11-16): so the parse of a file whose digest is believed from its stamp
/// ([`warm_config`]) is found without its text ever being read. The digest is
/// the one [`read_text`] took where `text` is provably that read
/// ([`held_digest`]), else one taken here.
///
/// The `Config` is held as an `Arc`, so a reader that only borrows it — the
/// resolve, a one-field read — shares the parse rather than cloning the whole
/// authority out of the memo and dropping it again.
type LastParse = Option<(String, [u8; 32], std::sync::Arc<Config>)>;

/// What the memo and the parse cache key `text` from `source` by: the
/// canonical source and the text's digest.
fn text_key(cache: &ParseCache, text: &str, source: &str) -> (String, [u8; 32]) {
    let named = canonical_source(cache, source);
    let digest = held_digest(cache, text, &named)
        .unwrap_or_else(|| *blake3::hash(text.as_bytes()).as_bytes());
    (named, digest)
}

/// The memo's parse, when it holds exactly `text` from `source`.
fn remembered(cache: &ParseCache, text: &str, source: &str) -> Option<std::sync::Arc<Config>> {
    let (named, digest) = text_key(cache, text, source);
    remembered_as(cache, &named, &digest)
}

/// The memo's parse of the authority canonically `named` whose bytes digest to
/// `digest`.
fn remembered_as(
    cache: &ParseCache,
    named: &str,
    digest: &[u8; 32],
) -> Option<std::sync::Arc<Config>> {
    let last = cache.state.last_parse.lock().ok()?;
    let (held_named, held_digest, config) = last.as_ref()?;
    let same = held_named == named && held_digest == digest;
    same.then(|| std::sync::Arc::clone(config))
}

/// Whether the memo holds exactly `text` from `source`, and if so, `with` over it.
fn with_remembered<T>(
    cache: &ParseCache,
    text: &str,
    source: &str,
    with: impl FnOnce(&Config) -> T,
) -> Option<T> {
    remembered(cache, text, source).map(|config| with(&config))
}

/// Keep `config` as the parse of `text` from `source`.
fn remember(cache: &ParseCache, text: &str, source: &str, config: std::sync::Arc<Config>) {
    let (named, digest) = text_key(cache, text, source);
    remember_as(cache, named, digest, config);
}

/// Keep `config` as the parse of the authority canonically `named` whose bytes
/// digest to `digest`.
fn remember_as(
    cache: &ParseCache,
    named: String,
    digest: [u8; 32],
    config: std::sync::Arc<Config>,
) {
    if let Ok(mut last) = cache.state.last_parse.lock() {
        *last = Some((named, digest, config));
    }
}

/// The parse of the authority at `path` read as `source`, WITHOUT READING ITS
/// TEXT, where its digest is believed from its stamp and this process or the
/// parse cache holds the parse of exactly those bytes (2026-11-16).
///
/// A hook call read the ~1 MB authority to key a parse it then answered from
/// the cache: measured, the read alone was most of the 2 ms its prologue took.
/// The digest [`read_text`] records is believed under git's racy rule — taken
/// only of a file that held still and was not racily clean — so a stamp equal to
/// the recorded one names the recorded bytes, and any later edit moves the
/// change time past it. Unix only, for [`text_digest`]'s reason; off unless the
/// parse cache is on. Anything not believed is `None`, and the caller reads.
fn warm_config(cache: &ParseCache, path: &Path, source: &str) -> Option<std::sync::Arc<Config>> {
    if !cfg!(unix) || !cache.state.on.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let named = canonical_source(cache, source);
    let stamp = crate::cache::stamp_in(cache.files(), path)?;
    let digest = recorded_digest(cache, &named, &stamp.fields)?;
    if let Some(config) = remembered_as(cache, &named, &digest) {
        return Some(config);
    }
    let config = std::sync::Arc::new(read_cached_parse(
        cache,
        &entry_for(cache, &named, "cfg")?,
        &parse_cache_key_as(&named, &digest),
    )?);
    remember_as(cache, named, digest, std::sync::Arc::clone(&config));
    Some(config)
}

/// [`warm_config`] under every gate [`parse_shared`] applies: the engine pin,
/// read off the file's head ([`read_head`]) and the version floor.
fn warm_parse(
    cache: &ParseCache,
    path: &Path,
    source: &str,
) -> Option<Result<std::sync::Arc<Config>>> {
    let config = warm_config(cache, path, source)?;
    let gated = || -> Result<std::sync::Arc<Config>> {
        crate::engine::check(
            &cache.env(),
            &read_head_in(cache.files(), path)?,
            source,
            crate::engine::running_stamp,
        )?;
        check_min_version(cache, &config, source)?;
        Ok(std::sync::Arc::clone(&config))
    };
    Some(gated())
}

/// A config's top-level lines, up to its first table header: all of it a pin is
/// read from ([`crate::engine::declared`] stops there), without the rest.
///
/// # Errors
///
/// As [`fs::read_to_string`].
pub fn read_head(path: &Path) -> io::Result<String> {
    read_head_in(&crate::fsio::files::Disk, path)
}

/// [`read_head`] through the run's filesystem: the head of the authority the
/// run's [`ParseCache`] reads, streamed, so an in-memory tree serves it too.
///
/// # Errors
///
/// As [`read_head`].
pub fn read_head_in(files: &dyn crate::fsio::files::Files, path: &Path) -> io::Result<String> {
    use std::io::BufRead as _;
    let mut reader = io::BufReader::new(files.open(path)?);
    let mut head = String::new();
    loop {
        let at = head.len();
        if reader.read_line(&mut head)? == 0 {
            break;
        }
        if head[at..].trim_start().starts_with('[') {
            head.truncate(at);
            break;
        }
    }
    Ok(head)
}

/// EVERYTHING ONE READER OF THE AUTHORITY KEEPS BETWEEN LOADS, AS A VALUE
/// (CLOUD-2904, AU26): whether the on-disk parse cache is on, where its entries
/// are filed, the memos of the last text, digest and parse, and the counts a
/// case asserts on.
///
/// These were process-wide statics, so two loads in one process shared a
/// switch, a directory and a count: one case switched the cache on for every
/// other, and a case's parse count moved by whatever ran beside it (a delta of
/// 40 asserted as 36, under `cargo test`'s threads). Held on the instance
/// (Meszaros, "Interacting Tests"; Gjengset, _Rust for Rustaceans_ ch. 6), each
/// case builds its own with [`ParseCache::at`] and reads its own counts.
///
/// [`ParseCache::process`] is the binary's default, switched on at `run`'s
/// entry as the static was. Carrying the run's own value from `run` to every
/// loader is task 58's per-run carrier; until then the loaders' callers outside
/// this module pass the default.
///
/// A CLONE IS THE SAME RUN (AU30): its configuration is copied and its
/// counts and memos ([`State`]) are shared, so the run's cache handed across a
/// blocking thread still counts into, and reads from, the run's own — where
/// the process default stood in and a step there read the process's
/// environment, not the case's.
#[derive(Debug, Clone)]
pub struct ParseCache {
    /// Where entries are filed: `None` resolves the state root (or a test's
    /// shared directory) per call, as the binary always did; `Some` is a
    /// directory one case owns.
    dir: Option<std::path::PathBuf>,
    /// Whether `dir` is a directory SHARED by many case processes, where a
    /// parse is filed and keyed by its text alone when no schema sits beside
    /// it ([`parse_cache_name`]). A property of this value (AU26), never of
    /// the process: decided per process it let one case switch every other
    /// case's keys mid-run.
    shares: bool,
    /// The filesystem [`read_text`] reads the authority from (CLOUD-2904
    /// AU31): the run's, so a case hands it a fresh in-memory one; `None` is
    /// the disk.
    files: Option<std::sync::Arc<dyn crate::fsio::files::Files>>,
    /// Where the run keeps its unit stores (CLOUD-2904 AU31): set when the
    /// run is built, `None` being the disk; a case hands an in-memory one.
    /// The parse cache files its own entries there too, so a case holding an
    /// in-memory set caches no parse on the disk.
    stores: Option<std::sync::Arc<dyn batten_facts::unit_store::Stores>>,
    /// The run's clock (CLOUD-2904 AU30): set when the run is built, `None`
    /// being the host's; a case hands a fake it moves, so no case moves
    /// another's.
    clock: Option<batten_ambient::clock::Clock>,
    /// The run's host environment (CLOUD-2904 AU30): set when the run is
    /// built; a case hands the scope it states, so no case reads another's.
    env: Option<batten_ambient::host::HostEnv>,
    /// The lap this run is (CLOUD-2904 AU30): its settings where a lap or a
    /// step run states them, `None` outside one. Configuration, so a clone
    /// handed across a blocking thread is still the same lap, where a process
    /// slot let one in-process run's lap answer another's.
    lap: Option<crate::lap_env::LapEnv>,
    /// What the run hands its children beyond its environment (CLOUD-2904
    /// AU30): the pairs a git hook publishes to the argv it runs in process,
    /// or a lap to the graph it runs in process.
    published: Vec<(String, String)>,
    /// Where the run writes (CLOUD-2904 AU30): this process's streams, or a
    /// collection its caller reads back.
    streams: batten_ambient::stdio::Streams,
    /// The lowest free space the run's disk watchers read.
    low_water: crate::low_water::LowWater,
    /// What answers the run's commands in place of a spawn (CLOUD-3135): a
    /// case's script, `None` spawning each.
    runner: Option<crate::exec::Runner>,
    /// What this run counts and remembers, shared by every clone of it.
    state: std::sync::Arc<State>,
}

/// What one run's [`ParseCache`] counts and remembers between loads: one value
/// behind an `Arc`, so every clone of the cache shares it, never a copy.
#[derive(Debug)]
struct State {
    /// Whether [`parse_remembered`] may answer from, and write to, the on-disk
    /// parse cache (CLOUD-2315). Off unless a caller turns it on, so a library
    /// caller and every unit test parse exactly as before and write nothing.
    on: std::sync::atomic::AtomicBool,
    /// Every full config load through this value (CLOUD-2095): a counter,
    /// never a clock, read as a delta around one call.
    parses: std::sync::atomic::AtomicUsize,
    /// How many times this value sliced an authority, for a case that holds a
    /// cached slice to slicing nothing.
    #[cfg(test)]
    forge_slices: std::sync::atomic::AtomicUsize,
    /// How many times [`declared_forge`] ran through this value, for a case
    /// that holds a verb-less call to reading no authority.
    #[cfg(test)]
    declares: std::sync::atomic::AtomicUsize,
    /// The last success, see [`LastParse`].
    last_parse: std::sync::Mutex<LastParse>,
    /// What [`read_text`] last read while the cache is on, see [`HeldDigest`].
    last_digest: std::sync::Mutex<HeldDigest>,
    /// What [`read_text`] last read, see [`HeldText`].
    last_text: std::sync::Mutex<HeldText>,
    /// The last spelling [`canonical_source`] resolved, and its answer: held on
    /// this value (AU26), so two readers in one process never answer from each
    /// other's working directory or filesystem.
    last_canonical: std::sync::Mutex<Option<(Asked, String)>>,
    /// The findings store's records as last read, see [`crate::findings::Memo`]:
    /// held on this value (AU30, AU31), so two runs in one process never answer
    /// from each other's store.
    findings: std::sync::Mutex<crate::findings::Memo>,
    /// The toolchain pin's repaired answers, see [`crate::pinned::Memo`]: held
    /// on this value (AU30), so two runs in one process never answer from each
    /// other's repair.
    pins: std::sync::Mutex<crate::pinned::Memo>,
    /// The policy evaluator census this run's loads count into, see
    /// [`crate::policy::Census`]: held on this value (AU30), so `-vv` reports
    /// what this run evaluated and no other.
    census: std::sync::OnceLock<std::sync::Arc<crate::policy::Census>>,
    /// What this run's rules acquired and cost, see [`crate::rules::RuleCensus`]:
    /// held on this value (AU30), so `-vv` and a case read this run's alone.
    rule_census: crate::rules::RuleCensus,
    /// What one lap's rows hand the rows after them, see
    /// [`crate::land::LapMemo`]: held on this value (AU30), so two runs in one
    /// process never read each other's trunk fetch or Ready reading.
    lap: crate::land::LapMemo,
    /// What this run's steps count and mark as they run, see
    /// [`crate::step::StepMemo`]: held on this value (AU30), so two runs in
    /// one process never count each other's records or flaky keys.
    steps: crate::step::StepMemo,
    /// What this run's mutation sweep keeps per root, see
    /// [`crate::mutate::SweepMemo`]: held on this value (AU30), so two runs in
    /// one process never key rows over each other's tree.
    sweep: crate::mutate::SweepMemo,
}

/// The entry filed at `path` under exactly `key`, in the run's unit stores.
fn read_entry(cache: &ParseCache, path: &Path, key: &str) -> Option<crate::cache::Body> {
    batten_facts::cache::read(cache.stores(), path, key)
}

/// File `body` at `path` under `key`, in the run's unit stores. Best-effort.
fn write_entry(cache: &ParseCache, path: &Path, key: &str, body: &[u8]) {
    batten_facts::cache::write(cache.stores(), path, key, body);
}

/// What [`canonical_source`] was asked: the spelling, and the working directory
/// when the spelling is relative, since the answer is a function of both.
type Asked = (String, Option<std::path::PathBuf>);

impl ParseCache {
    /// A parse cache that is off, filing under the state root once switched on.
    #[must_use]
    pub fn off() -> Self {
        Self {
            dir: None,
            shares: false,
            files: None,
            stores: None,
            clock: None,
            env: None,
            lap: None,
            published: Vec::new(),
            streams: batten_ambient::stdio::Streams::default(),
            low_water: crate::low_water::LowWater::default(),
            runner: None,
            state: std::sync::Arc::new(State::new(false)),
        }
    }
}

impl State {
    /// Nothing counted or remembered yet, the on-disk cache switched `on`.
    const fn new(on: bool) -> Self {
        Self {
            on: std::sync::atomic::AtomicBool::new(on),
            parses: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            forge_slices: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            declares: std::sync::atomic::AtomicUsize::new(0),
            last_parse: std::sync::Mutex::new(None),
            last_digest: std::sync::Mutex::new(None),
            last_text: std::sync::Mutex::new(None),
            last_canonical: std::sync::Mutex::new(None),
            findings: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            pins: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            census: std::sync::OnceLock::new(),
            rule_census: crate::rules::RuleCensus::new(),
            lap: crate::land::LapMemo::new(),
            steps: crate::step::StepMemo::new(),
            sweep: crate::mutate::SweepMemo::new(),
        }
    }
}

impl ParseCache {
    /// The policy evaluator census this run's loads count into.
    #[must_use]
    pub fn census(&self) -> &std::sync::Arc<crate::policy::Census> {
        self.state.census.get_or_init(std::sync::Arc::default)
    }

    /// What this run's rules acquired and cost.
    #[must_use]
    pub fn rule_census(&self) -> &crate::rules::RuleCensus {
        &self.state.rule_census
    }

    /// This run keeping its unit stores in `stores` rather than on disk
    /// (CLOUD-2904 AU31): an in-memory set in a case, so no case shares a
    /// store with another or reaches a file.
    #[must_use]
    pub fn with_stores(
        mut self,
        stores: std::sync::Arc<dyn batten_facts::unit_store::Stores>,
    ) -> Self {
        self.stores = Some(stores);
        self
    }

    /// The same stores as a shared handle, for a value that outlives a borrow
    /// of this cache (a sweep's promoter, working beside the run).
    #[must_use]
    pub fn shared_stores(&self) -> std::sync::Arc<dyn batten_facts::unit_store::Stores> {
        self.stores
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(batten_facts::unit_store::OnDisk))
    }

    /// Where this run keeps its unit stores: the set handed, else the disk.
    #[must_use]
    pub fn stores(&self) -> &dyn batten_facts::unit_store::Stores {
        self.stores
            .as_deref()
            .unwrap_or(&batten_facts::unit_store::OnDisk)
    }

    /// This run reading time from `clock` rather than the host's (CLOUD-2904
    /// AU30): a fake in a case, so no case moves another's clock.
    #[must_use]
    pub fn with_clock(mut self, clock: batten_ambient::clock::Clock) -> Self {
        self.clock = Some(clock);
        self
    }

    /// The run's clock: the one handed, else the host's.
    #[must_use]
    pub fn clock(&self) -> batten_ambient::clock::Clock {
        self.clock.clone().unwrap_or_default()
    }

    /// This run reading the host environment through `env` (CLOUD-2904 AU30):
    /// the scope a case states, so no case reads another's.
    #[must_use]
    pub fn with_host_env(mut self, env: batten_ambient::host::HostEnv) -> Self {
        self.env = Some(env);
        self
    }

    /// The run's host environment: the one handed; else, while readers still
    /// move off it, the scope the process slot holds; else the host's own.
    #[must_use]
    pub fn env(&self) -> std::borrow::Cow<'_, batten_ambient::host::HostEnv> {
        self.env.as_ref().map_or_else(
            || std::borrow::Cow::Owned(batten_ambient::host::current().unwrap_or_default()),
            std::borrow::Cow::Borrowed,
        )
    }

    /// This run as the lap `lap` states (CLOUD-2904 AU30): a lap or a step
    /// run's settings, carried by the run rather than a process slot.
    #[must_use]
    pub fn with_lap_env(mut self, lap: crate::lap_env::LapEnv) -> Self {
        self.lap = Some(lap);
        self
    }

    /// The lap this run is, if it is one.
    #[must_use]
    pub const fn lap_env(&self) -> Option<&crate::lap_env::LapEnv> {
        self.lap.as_ref()
    }

    /// This run handing `pairs` to its children and answering them itself
    /// (CLOUD-2904 AU30), as a spawned engine's environment would hold them.
    #[must_use]
    pub fn with_published(mut self, pairs: Vec<(String, String)>) -> Self {
        self.published = pairs;
        self
    }

    /// What this run publishes, in order.
    #[must_use]
    pub fn published(&self) -> &[(String, String)] {
        &self.published
    }

    /// The value this run publishes for `name`, if any.
    #[must_use]
    pub fn published_var(&self, name: &str) -> Option<String> {
        self.published
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    }

    /// This run writing to `streams` (CLOUD-2904 AU30).
    #[must_use]
    pub fn with_streams(mut self, streams: batten_ambient::stdio::Streams) -> Self {
        self.streams = streams;
        self
    }

    /// The lowest free space this run's disk watchers read.
    #[must_use]
    pub const fn low_water(&self) -> &crate::low_water::LowWater {
        &self.low_water
    }

    /// Where this run writes.
    #[must_use]
    pub const fn streams(&self) -> &batten_ambient::stdio::Streams {
        &self.streams
    }

    /// The run's stdout: this process's, or its caller's collection.
    #[must_use]
    pub fn stdout(&self) -> batten_ambient::stdio::Console {
        self.streams.stdout()
    }

    /// The run's stderr, as [`ParseCache::stdout`].
    #[must_use]
    pub fn stderr(&self) -> batten_ambient::stdio::Console {
        self.streams.stderr()
    }

    /// This run's commands answered by `runner` where it scripts them
    /// (CLOUD-3135), each other one spawned.
    #[must_use]
    pub fn with_runner(mut self, runner: crate::exec::Runner) -> Self {
        self.runner = Some(runner);
        self
    }

    /// The run's scripted answer for `command`, if it has one.
    #[must_use]
    pub fn scripted(&self, command: &[String]) -> Option<crate::exec::Answered> {
        self.runner.as_ref()?.answer(command)
    }

    /// What this run's lap publishes to its gate: none outside a lap.
    #[must_use]
    pub fn lap_published(&self) -> Vec<(String, String)> {
        self.lap
            .as_ref()
            .map_or_else(Vec::new, |lap| lap.published.clone())
    }

    /// The lap setting `name`: the lap's where this run is one and `name` is
    /// one of the lap's, else the run's environment's.
    #[must_use]
    pub fn lap_var(&self, name: &str) -> Option<String> {
        crate::lap_env::var(self.lap.as_ref(), &self.env(), name)
    }

    /// This cache reading through `files` rather than the disk (CLOUD-2904
    /// AU31): the run's filesystem, so two in-process runs each read their own.
    #[must_use]
    pub fn with_files(mut self, files: std::sync::Arc<dyn crate::fsio::files::Files>) -> Self {
        self.files = Some(files);
        self
    }

    /// The filesystem this cache reads through: the one handed, else the disk.
    #[must_use]
    pub fn files(&self) -> &dyn crate::fsio::files::Files {
        self.files.as_deref().unwrap_or(&crate::fsio::files::Disk)
    }

    /// The same filesystem as a shared handle, for a value that outlives a
    /// borrow of this cache (a store kept across polls).
    #[must_use]
    pub fn shared_files(&self) -> std::sync::Arc<dyn crate::fsio::files::Files> {
        self.files
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(crate::fsio::files::Disk))
    }

    /// The findings store's records as this run last read them.
    #[must_use]
    pub fn findings_memo(&self) -> &std::sync::Mutex<crate::findings::Memo> {
        &self.state.findings
    }

    /// What this run's lap rows hand the rows after them.
    #[must_use]
    pub fn lap_memo(&self) -> &crate::land::LapMemo {
        &self.state.lap
    }

    /// What this run's steps have counted and marked.
    #[must_use]
    pub fn step_memo(&self) -> &crate::step::StepMemo {
        &self.state.steps
    }

    /// What this run's mutation sweep has kept per root.
    #[must_use]
    pub fn sweep_memo(&self) -> &crate::mutate::SweepMemo {
        &self.state.sweep
    }

    /// The toolchain pin's answers as this run repaired them.
    #[must_use]
    pub fn pins_memo(&self) -> &std::sync::Mutex<crate::pinned::Memo> {
        &self.state.pins
    }

    /// The binary's default: one per process, switched on by [`persist_parses`].
    ///
    /// Filed under a test harness's shared directory when one was set before
    /// this value is first touched (the harness sets it, then calls
    /// [`persist_parses`]); a value touched earlier files under the state root,
    /// which costs a decode, never a wrong answer.
    #[must_use]
    pub fn process() -> &'static Self {
        static PROCESS: std::sync::LazyLock<ParseCache> = std::sync::LazyLock::new(|| {
            crate::testing::shared_policy_cache().map_or_else(ParseCache::off, ParseCache::shared)
        });
        &PROCESS
    }

    /// A parse cache, off until switched on, filing under `dir` as a directory
    /// many case processes share ([`ParseCache::shares`]).
    #[must_use]
    pub fn shared(dir: &Path) -> Self {
        Self {
            dir: Some(dir.to_path_buf()),
            shares: true,
            ..Self::off()
        }
    }

    /// A parse cache that is ON and files every entry under `dir`, which the
    /// caller owns: a case's own fixture, shared with no other case.
    #[must_use]
    pub fn at(dir: &Path) -> Self {
        Self {
            dir: Some(dir.to_path_buf()),
            state: std::sync::Arc::new(State::new(true)),
            ..Self::off()
        }
    }

    /// A cache for one run: filing where this one files and switched as this
    /// one is, reading through the same filesystem and stores, holding none of
    /// its memos, counters or census (CLOUD-2904 AU30). What a run takes where
    /// none was handed, so two runs in one process never read each other's
    /// counts; the binary is one run, so it reads the same.
    #[must_use]
    pub fn for_one_run(&self) -> Self {
        Self {
            dir: self.dir.clone(),
            shares: self.shares,
            files: self.files.clone(),
            stores: self.stores.clone(),
            clock: self.clock.clone(),
            env: self.env.clone(),
            lap: self.lap.clone(),
            published: self.published.clone(),
            streams: self.streams.clone(),
            low_water: crate::low_water::LowWater::default(),
            runner: self.runner.clone(),
            state: std::sync::Arc::new(State::new(
                self.state.on.load(std::sync::atomic::Ordering::Relaxed),
            )),
        }
    }

    /// Answer from, and write to, the on-disk parse cache from now on.
    pub fn switch_on(&self) {
        self.state
            .on
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// How many full config loads went through this value. Monotonic.
    #[must_use]
    pub fn parses(&self) -> usize {
        self.state.parses.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// How many times [`declared_forge`] read the authority through this value.
    #[cfg(test)]
    pub(crate) fn declares(&self) -> usize {
        self.state
            .declares
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// THE HOOK PATH PARSES THE AUTHORITY ONCE PER EDIT, NOT ONCE PER CALL
/// (CLOUD-2315).
///
/// [`parse_remembered`] made one adjudication parse once; every adjudication is
/// still its own process, and each paid the whole parse again — measured on one
/// container, 8.5 ms to deserialize and 7.4 ms to validate this repository's
/// 583 KB authority, against a 10 ms per-call target. The result is the pure
/// function of `(text, source)` the doc above already relies on, so a validated
/// `Config` stored under a key over both, and over this binary's identity, is
/// the same answer at the cost of one decode.
///
/// **A STALE ENTRY CANNOT ANSWER.** The key carries the bytes and the source,
/// and `crate::cache::key` adds the format and the running binary's build ID, so
/// an edit, a code change or a different file is a miss that re-parses — the
/// `.rvm` cache's contract, through the same module. A refusal is never stored,
/// so a broken authority is re-judged every time. And
/// `one_config_survives_the_parse_cache_unchanged` holds the encoding to a
/// lossless round trip over this repository's own authority, so a field the
/// encoding drops fails a test before it can be served.
///
/// `MessagePack`, measured: a hit is one read, a key, an integrity check and a
/// decode — the decode 4.3M instructions under callgrind — against the 16 ms
/// parse, and the hook path went 81.0 -> 62.8 ms mean on one container. It is the slowest of the binary formats in the shared benchmark;
/// the faster ones either cannot decode `Config`'s `untagged` types (postcard,
/// bitcode's serde mode) or need a derive on every config type (rkyv).
pub fn persist_parses() {
    ParseCache::process().switch_on();
}

/// Bump on any change to how an entry is written; every older entry then misses.
const PARSE_CACHE_FORMAT: &str = "batten-config-msgpack-2";

/// One entry per authority FILE, overwritten on a miss, so the cache never grows
/// past the number of authorities this machine loads. Named by the canonical
/// path, so two repositories each loading `./batten.toml` do not take turns
/// evicting one entry.
fn parse_cache_path(cache: &ParseCache, source: &str) -> Option<std::path::PathBuf> {
    entry_for(cache, &parse_cache_name(cache, source), "cfg")
}

/// What a parse entry is filed and keyed under besides the text.
///
/// The source's canonical path, except under a test's shared directory with
/// no schema beside the source (CLOUD-2904): a success is a function of the
/// text and that sibling schema ([`binary_is_behind_the_config`]) and of
/// nothing else of the path, so with no sibling every fixture of the same
/// text is one entry. Keyed by the path there, every case's own fixture was
/// its own entry and each case process paid the whole parse (37M of an
/// `owner_ruling` case's 161M Ir). A source with a sibling keeps its path.
fn parse_cache_name(cache: &ParseCache, source: &str) -> String {
    let sibling = Path::new(source).parent().is_some_and(|root| {
        cache
            .files()
            .exists(&root.join(crate::config_model::SCHEMA_PATH))
    });
    if cache.shares && !sibling {
        return String::from("no-schema");
    }
    canonical_source(cache, source)
}

/// The entry for the authority canonically `named`, with `extension`.
fn entry_for(cache: &ParseCache, named: &str, extension: &str) -> Option<std::path::PathBuf> {
    // THE DIRECTORY THIS VALUE OWNS FIRST (AU26): a case's own, shared with no
    // other case.
    if let Some(owned) = &cache.dir {
        return Some(owned.join("config").join(format!(
            "{}.{extension}",
            blake3::hash(named.as_bytes()).to_hex()
        )));
    }
    // A TEST'S SHARED DIRECTORY is that `dir` too ([`ParseCache::shared`],
    // CLOUD-2904): an entry is a function of its key alone, and each case
    // process has its own state root, so keyed per root every case re-parsed the
    // whole authority — 212M of a whole-policy case's 227M Ir.
    let root = crate::cache::root_under(&crate::state::state_root_in(&cache.env()).ok()?)?;
    Some(root.join("config").join(format!(
        "{}.{extension}",
        blake3::hash(named.as_bytes()).to_hex()
    )))
}

/// Bump on any change to how a digest record is written ([`record_digest`]).
const DIGEST_CACHE_FORMAT: &str = "batten-config-digest-1";

/// What the parse cache answered for one config's `[forge]` table.
#[derive(Debug)]
enum CachedForge {
    /// The cache held a validated `Config` for these bytes: its row, itself
    /// `None` where the config declares none.
    Held(Option<crate::rest::Forge>),
    /// The cache held nothing for these bytes, or is off for this process.
    Missed,
}

/// The `[forge]` table of the validated `Config` the parse cache holds for
/// exactly `text` from `source`; never a parse, and off unless the cache is on
/// for this process. The decoded `Config` is moved into the memo for the
/// resolve that follows rather than cloned out to a caller that reads one
/// table.
fn forge_from_cache(cache: &ParseCache, text: &str, source: &str) -> CachedForge {
    if !cache.state.on.load(std::sync::atomic::Ordering::Relaxed) {
        return CachedForge::Missed;
    }
    with_remembered(cache, text, source, |config| config.forge_raw().clone())
        .or_else(|| {
            let config = read_cached_parse(
                cache,
                &parse_cache_path(cache, source)?,
                &parse_cache_key(cache, text, source),
            )?;
            let forge = config.forge_raw().clone();
            remember(cache, text, source, std::sync::Arc::new(config));
            Some(forge)
        })
        .map_or(CachedForge::Missed, CachedForge::Held)
}

/// The digest [`read_text`] took of `text`, when `text` IS the allocation it
/// last handed out and it was read from `named` (CLOUD-2608) — so a digest is
/// never lent to bytes it was not taken of.
fn held_digest(cache: &ParseCache, text: &str, named: &str) -> Option<[u8; 32]> {
    let last = cache.state.last_digest.lock().ok()?;
    let (path, digest, held) = last.as_ref()?;
    (path == named && same_allocation(held, text)).then_some(*digest)
}

/// What [`read_text`] last read, while the parse cache is on: the canonical
/// path, BLAKE3 of the text, and the text itself — held, so its allocation
/// cannot be reused under [`held_digest`].
type HeldDigest = Option<(String, [u8; 32], std::sync::Arc<String>)>;

/// Where `named`'s digest is recorded: beside its parse entry. `named` is
/// already canonical, so it is not canonicalised again.
fn digest_path(cache: &ParseCache, named: &str) -> Option<std::path::PathBuf> {
    entry_for(cache, named, "digest")
}

/// The key a digest record carries: its own format, over the canonical path.
fn digest_key(named: &str) -> String {
    crate::cache::key(DIGEST_CACHE_FORMAT, &[named.as_bytes()])
}

/// The digest recorded for `named` beside exactly these stamp `fields`.
fn recorded_digest(cache: &ParseCache, named: &str, fields: &str) -> Option<[u8; 32]> {
    let body = read_entry(cache, &digest_path(cache, named)?, &digest_key(named))?;
    let text = std::str::from_utf8(&body).ok()?;
    let (held, hex) = text.split_once('\n')?;
    if held != fields {
        return None;
    }
    blake3::Hash::from_hex(hex)
        .ok()
        .map(|hash| *hash.as_bytes())
}

/// Record `digest` for `named`, read at `at` while its stamp was `stamp`, when
/// `wanted` and the read was clear of the racy window measured from before it.
///
/// CALLED ON EVERY PATH, SO THE CLOCK DECIDES WHAT IS WRITTEN, NEVER WHICH
/// FUNCTION RUNS (CLOUD-2904): the racy test sat in the caller, so whether this
/// ran was a race between a fixture's write and the machine's speed, and 24
/// cases ran it on one reach recording of unchanged code and not on the next,
/// moving their mutant keys for nothing.
fn record_digest(
    cache: &ParseCache,
    named: &str,
    (stamp, at): (&crate::cache::Stamp, std::time::Duration),
    digest: &[u8; 32],
    wanted: bool,
) {
    if !wanted || stamp.racily_clean(at) {
        return;
    }
    let Some(path) = digest_path(cache, named) else {
        return;
    };
    let hex = blake3::Hash::from(*digest).to_hex();
    write_entry(
        cache,
        &path,
        &digest_key(named),
        format!("{}\n{hex}", stamp.fields).as_bytes(),
    );
}

/// The digest of `text`, read from `path` at `at` while it was `stamp`:
/// believed from its record where the file held still across the read, else
/// hashed — and recorded where it held still, clear of the racy window measured
/// from BEFORE the read, on unix (CLOUD-2608). Unix only both ways: a stamp
/// elsewhere carries no ctime, so an in-place edit restoring the mtime would
/// read as unchanged.
///
/// The stamp only decides whether a recorded digest is BELIEVED; it never
/// enters a key, which stays a function of the bytes as `crate::cache` requires.
fn text_digest(
    cache: &ParseCache,
    path: &Path,
    named: &str,
    (stamp, at): (&crate::cache::Stamp, std::time::Duration),
    text: &str,
) -> [u8; 32] {
    let still = crate::cache::stamp_in(cache.files(), path).is_some_and(|after| after == *stamp);
    let believed = still && cfg!(unix);
    let recorded = if believed {
        recorded_digest(cache, named, &stamp.fields)
    } else {
        None
    };
    let digest = recorded.unwrap_or_else(|| *blake3::hash(text.as_bytes()).as_bytes());
    record_digest(
        cache,
        named,
        (stamp, at),
        &digest,
        believed && recorded.is_none(),
    );
    digest
}

/// Whether `text` IS `held` — the same address and length. Sound only where
/// the caller keeps `held` alive, so its address cannot be reused by another
/// string; both callers hold it in a memo.
fn same_allocation(held: &str, text: &str) -> bool {
    std::ptr::eq(held.as_ptr(), text.as_ptr()) && held.len() == text.len()
}

type HeldText = Option<(String, std::time::Duration, std::sync::Arc<String>)>;

/// The authority's text, read once per process while the file is unchanged
/// (CLOUD-2315).
///
/// A hook call read the 956 KB authority three times — the engine pin, the
/// `[forge]` prologue and the resolve — each a fresh allocation, a UTF-8 pass
/// and ~234 newly faulted pages. The memo is keyed by the file's stat identity
/// (device, inode, size, mtime, ctime), so `./batten.toml` and its absolute path
/// are one entry, and it is believed only while that identity is unchanged and
/// the file is not racily clean against the moment it was read
/// (`crate::cache::Stamp`, git's rule) — an edit between two reads is re-read.
///
/// # Errors
///
/// As [`fs::read_to_string`], whose error a missing or unreadable file still
/// returns.
/// An `Arc<String>` rather than an `Arc<str>`: the second would copy the whole
/// text out of the `String` the read produced, the first moves it.
pub fn read_text(cache: &ParseCache, path: &Path) -> io::Result<std::sync::Arc<String>> {
    let files = cache.files();
    let Some(stamp) = crate::cache::stamp_in(files, path) else {
        return files.source_text(path).map(std::sync::Arc::from);
    };
    if let Ok(last) = cache.state.last_text.lock()
        && let Some((held, at, text)) = last.as_ref()
        && unchanged_since(held, *at, &stamp)
    {
        return Ok(std::sync::Arc::clone(text));
    }
    let at = crate::cache::now(&cache.clock());
    let text = std::sync::Arc::new(files.source_text(path)?);
    // THE DIGEST THE PARSE KEY TAKES, ONLY WHILE THE PARSE CACHE IS ON (CLOUD-2608):
    // the hook re-hashed this 956 KB text on every call to key its parse entry.
    // Off the cache, nothing here touches a cache directory.
    if cache.state.on.load(std::sync::atomic::Ordering::Relaxed) {
        let named = canonical_source(cache, &path.to_string_lossy());
        let digest = text_digest(cache, path, &named, (&stamp, at), &text);
        if let Ok(mut last) = cache.state.last_digest.lock() {
            *last = Some((named, digest, std::sync::Arc::clone(&text)));
        }
    }
    if let Ok(mut last) = cache.state.last_text.lock() {
        *last = Some((stamp.fields, at, std::sync::Arc::clone(&text)));
    }
    Ok(text)
}

/// Whether the file read as `held` at `at` is the one `now` describes, by git's
/// racy rule.
fn unchanged_since(held: &str, at: std::time::Duration, now: &crate::cache::Stamp) -> bool {
    held == now.fields && !now.racily_clean(at)
}

/// The name an authority is cached under: its canonical path, so the same file
/// reached as `./batten.toml` and as an absolute path is ONE entry (CLOUD-2315 —
/// one hook call reached it both ways and missed itself).
///
/// The last answer is kept: one hook call asks about the same spelling four
/// times (the memo, the entry path, the key, the memo again), and each was a
/// `realpath` walk. Only the spelling is remembered, never a file's contents,
/// so a symlink retargeted mid-process is the one thing it can miss.
fn canonical_source(cache: &ParseCache, source: &str) -> String {
    // A relative spelling is a function of the working directory too, so the
    // directory is part of what was asked.
    let asked: Asked = (
        source.to_owned(),
        Path::new(source)
            .is_relative()
            .then(|| std::env::current_dir().ok())
            .flatten(),
    );
    if let Ok(last) = cache.state.last_canonical.lock()
        && let Some((held, answered)) = last.as_ref()
        && *held == asked
    {
        return answered.clone();
    }
    let answered = cache.files().canonicalize(Path::new(source)).map_or_else(
        |_| source.to_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    if let Ok(mut last) = cache.state.last_canonical.lock() {
        *last = Some((asked, answered.clone()));
    }
    answered
}

/// Everything a validated `Config` is a function of.
///
/// The text enters by its BLAKE3, which names it as the text would: the digest
/// [`read_text`] took where `text` is provably that read ([`held_digest`]),
/// else one taken here (CLOUD-2608).
fn parse_cache_key(cache: &ParseCache, text: &str, source: &str) -> String {
    if cache.shares {
        return parse_cache_key_as(
            &parse_cache_name(cache, source),
            blake3::hash(text.as_bytes()).as_bytes(),
        );
    }
    let (named, digest) = text_key(cache, text, source);
    parse_cache_key_as(&named, &digest)
}

/// [`parse_cache_key`] for the authority canonically `named` whose bytes digest
/// to `digest`.
fn parse_cache_key_as(named: &str, digest: &[u8; 32]) -> String {
    crate::cache::key(PARSE_CACHE_FORMAT, &[named.as_bytes(), digest])
}

/// The cached `Config` at `path`, when it was written under exactly `key`.
fn read_cached_parse(cache: &ParseCache, path: &Path, key: &str) -> Option<Config> {
    rmp_serde::from_slice(&read_entry(cache, path, key)?).ok()
}

/// Store `config` under `key`. Best-effort: a cache that cannot be written is a
/// parse next time, never a failure of this one.
fn write_cached_parse(cache: &ParseCache, path: &Path, key: &str, config: &Config) {
    if let Ok(body) = rmp_serde::to_vec_named(config) {
        write_entry(cache, path, key, &body);
    }
}

fn parse_ungated_with(
    cache: &ParseCache,
    text: &str,
    source: &str,
    grammar: Grammar,
) -> Result<Config> {
    cache
        .state
        .parses
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // THE COMMON CASE COSTS ONE PARSE, and it used to cost three.
    //
    // A config this build fully understands succeeds here and is DONE — it
    // never enters the prune and is never re-parsed. The earlier shape probed
    // with a `toml::Table` parse first, threw that away, then parsed `Config`
    // twice more; over a 583 KB authority on `batten adjudicate`'s per-call path
    // that is two full parses bought for nothing. The Table probe existed to
    // make malformed TOML a hard refusal before the prune, and it is redundant:
    // a syntax error is not an unknown key, so the prune declines it and the
    // same `config_error` is raised below over the same bytes (review caught
    // this; `a_file_that_is_not_toml_is_still_refused` is what holds it).
    //
    // `config_error` STILL WORDS WHAT IS LEFT, and the two changes compose
    // rather than compete (CLOUD-1449 beside CLOUD-1428). That row made an
    // unknown key SAY it might be a stale binary; this one makes an unknown key
    // cost its own row instead of the file. What reaches the error arm is a
    // failure the prune could not localise to a row — a key on the top-level
    // table, or one inside a plain `[section]` — and for exactly those the skew
    // reading is still the most useful thing to say.
    let (mut config, dropped) = if let Ok(config) = toml::from_str::<Config>(text) {
        (config, Vec::new())
    } else {
        // Lazy for the reason the override arm above records: the clean
        // path pays nothing, which is what this function's own doc claims
        // and what binding it eagerly made false.
        let pruned = prune_unresolvable::<Config>(
            text,
            binary_is_behind_the_config(cache.files(), source, text),
        );
        let config = match pruned.config {
            Some(config) => config,
            None => toml::from_str(&pruned.text)
                .map_err(|err| config_error(source, &pruned.text, &err))?,
        };
        (config, pruned.dropped)
    };
    *config.unresolvable_mut() = dropped;
    if *config.version_raw() != SUPPORTED_VERSION {
        return Err(UsageError::raise(format!(
            "unsupported config version {} in {source}; this build supports version {SUPPORTED_VERSION}",
            config.version_raw()
        )));
    }
    // NORMALISE BEFORE VALIDATING, so every later reader — the gates, the
    // emitted line, `policy rule`, a receipt — sees one spelling (CLOUD-1638).
    // A consumer may write `task-read-first` or `task_read_first`; nothing
    // downstream should have to know that, and `emit` round-trips the space
    // form, so the canonical spelling is what a re-emitted config carries too.
    //
    // Unconditional, and cheap: a config that has already adopted the space
    // form is rewritten to itself. Doing it here rather than in the validator
    // is what makes it a parse-time property rather than a check somebody can
    // run late.
    // ONLY FOR A CONSUMER THAT HAS ADOPTED THE GRAMMAR, which is the same
    // exemption the grammar and collapse arms take and must be the same one.
    // A tree declaring no vocabulary spells its ids however it likes —
    // `no-todo` is that consumer's whole name for the row, not a spelling of a
    // three-word one — and rewriting it to `no todo` would rename a row nobody
    // asked to rename. Measured: 22 cases failed on exactly that.
    if !config.vocabulary_raw().is_empty() {
        for rule in config.rules_mut() {
            rule.id = crate::verdict::normalise_rule_id(&rule.id);
        }
    }
    validate_tables(&config, text, source, grammar)?;
    Ok(config)
}

/// The identity of the running binary (CLOUD-2903): the package version for
/// the release build, a dev pre-release for every other
/// (`crates/batten/build/identity.rs`).
///
/// Stamped once per build by `build.rs` rather than re-typed, so the gate
/// compares against the build that is actually running, and a build that is
/// not the release never carries the release's identity.
pub const VERSION: &str = env!("BATTEN_BUILD_VERSION");

/// The package version `Cargo.toml` declares: the release this source is, or
/// will be cut as. A floor and a release pin name a release, so the readers
/// that compare against one of those, rather than name this build, read this.
pub const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Refuse a config this build is too old to honour (CLOUD-33).
///
/// `min_batten_version` is the config author's statement of the oldest binary
/// that understands the file. A binary below it cannot honour the policy the
/// file describes — and a gate that runs anyway is worse than one that refuses,
/// because it reports green over rules it silently did not understand.
///
/// This is [`UsageError`] (→ exit `1`), the same class as an unreadable or
/// unsupported-version config: bad *input* for this binary, never a
/// [`crate::ExitCode::Violation`]. A violation is a verdict about the
/// repository; refusing to run is a statement about the invocation, and
/// conflating them would have a harness read "this binary is too old" as
/// "policy denied this call" (§7).
///
/// Equal-or-newer runs. An unparseable version on either side is refused rather
/// than skipped, because "cannot compare" is not "compatible".
fn check_min_version(
    cache: &crate::config::ParseCache,
    config: &Config,
    source: &str,
) -> Result<()> {
    let Some(required) = config.min_batten_version_raw().as_deref() else {
        return Ok(()); // The file does not speak to a minimum: nothing to gate.
    };
    let required = semver::Version::parse(required).map_err(|err| {
        UsageError::raise(format!(
            "invalid min_batten_version {required:?} in {source}: {err}"
        ))
    })?;
    // Through `build_is_below`, so the pruning arm cannot disagree with this
    // report about whether the build is behind. `required` is re-rendered from
    // the parsed value above, which is what keeps the two readings byte-equal.
    if build_is_below(&required.to_string()) {
        // BELOW THE FLOOR IS A STALE BINARY, DEFINITIVELY, AND REFUSING IT WAS
        // THE FAIL-OPEN (CLOUD-1572).
        //
        // This raised a `UsageError` — exit `1` — and `exit.rs` makes only `2` a
        // denial precisely so no failure path can block a call. So the harness
        // read the refusal as a non-blocking hook error and ran every mediated
        // tool anyway: the one state where batten is CERTAIN it cannot be
        // trusted was the state in which it stopped refusing anything.
        //
        // The certainty is what makes reporting the right answer rather than a
        // relaxation. Everywhere else the loader is guessing whether a value it
        // cannot read is a typo or schema skew; here the config has SAID which
        // release it needs and this build is below it. Nothing is inferred, no
        // artifact is consulted, and it works in every repository because the
        // binary already carries both halves — its own version, and its own
        // derived schema.
        //
        // Loud, and on every load rather than once: this is the state where a
        // session silently enforces a rule set it cannot fully read.
        report(
            &mut cache.stderr(),
            &format!(
                "{source} requires batten {required} or newer and this build is \
             {VERSION} — rows this build cannot read are DROPPED and named below, \
             so gates they carry are NOT enforced. Rebuild or fetch {required}."
            ),
        );
    }
    Ok(())
}

/// Write one line of report to `err`, the run's stderr, through [`crate::output`] rather than
/// `eprintln!` — the workspace lint bans `print*!` in library code, and a
/// `print`-shaped write has no mode to consult, so `--quiet` could only ever be
/// a promise.
///
/// Best effort: a load that cannot report is still a load, and turning a failed
/// write into a failed load is the opposite of what this exists for.
pub(crate) fn report(err: &mut dyn std::io::Write, text: &str) {
    let _ = crate::output::error(crate::output::Mode::default(), err, text);
}

/// The JSON Schema for `batten.toml`, derived from [`Config`].
///
/// Derived, never hand-authored (CLOUD-33, `DoR` §1): the schema is generated
/// from the very types `parse` deserializes into, so it cannot describe a
/// config this binary would refuse — nor miss a key it accepts.
///
/// Emitted as byte-stable pretty JSON (§6): `schemars` orders properties
/// deterministically, so identical input yields identical bytes and the drift
/// gate never fails at random.
///
/// # Errors
///
/// Returns an error only if serialization itself fails, which for this
/// data-only tree does not occur in practice.
///
/// Derived ONCE per process (CLOUD-1876): it is a pure function of the
/// compiled-in type, and every failing config load used to pay for it again.
/// Across processes it is still recomputed, so a stale committed artifact still
/// disagrees with the derivation the next run makes.
pub fn schema() -> Result<String> {
    PROCESS_SCHEMA.schema()
}

/// The derivation every caller in this process shares: the schema is a pure
/// function of the compiled-in type, so one cache is correct for all of them.
static PROCESS_SCHEMA: SchemaDerivation = SchemaDerivation::new();

/// A schema derivation and its count, on the value (AU26): a case owns its
/// own, so a count read around one call is never another case's derivation.
#[derive(Debug, Default)]
pub struct SchemaDerivation {
    derived: std::sync::OnceLock<String>,
    count: std::sync::atomic::AtomicUsize,
}

impl SchemaDerivation {
    /// A derivation that has derived nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            derived: std::sync::OnceLock::new(),
            count: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The schema, derived on first call and served from this value after.
    ///
    /// # Errors
    ///
    /// Only if serialization fails, which for this data-only tree does not
    /// occur in practice.
    pub fn schema(&self) -> Result<String> {
        if let Some(derived) = self.derived.get() {
            return Ok(derived.clone());
        }
        self.count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut derived = schemars::schema_for!(Config);
        cap_text_leaves(&mut derived)?;
        let derived = batten_facts::json::to_string_pretty(&derived)?;
        Ok(self.derived.get_or_init(|| derived).clone())
    }

    /// How many times this value has derived. A counter, never a clock.
    #[must_use]
    pub fn derivations(&self) -> usize {
        self.count.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Whether the committed authority was there to read (CLOUD-70).
///
/// A named type rather than a `bool` because it travels: [`crate::resolve`]
/// carries it into attribution, where "the authority was absent" is what makes
/// every emitted key read `default` rather than `repo-config`. A bare boolean at
/// that call site would say nothing about which way `true` points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Authority {
    /// A `batten.toml` was found and parsed.
    Present,
    /// No `batten.toml` exists, so [`defaults`] is the whole configuration.
    Absent,
}

/// The one stderr line an unconfigured run emits (§6: stderr is messaging).
///
/// It names the consequence and the fix, not just the fact — the shape
/// [`crate::transcript::ABSENT_NOTICE`] uses. "There is no `batten.toml`" is a
/// filesystem observation; "the built-in defaults are what just gated your tree,
/// and here is how to state your own" is what a reader has to act on.
///
/// Exactly one line, and only on stderr: stdout stays the findings channel and
/// must be byte-identical to a run whose committed authority states the same
/// effective config, which is also why no `-J` field pairs with this.
///
/// The file name is written out rather than interpolated from [`CONFIG_FILE`],
/// because a `const` cannot format one; `tests::the_defaults_note_names_the_config_file`
/// is what keeps the two from drifting.
pub const DEFAULTS_NOTE: &str =
    "no batten.toml; running on built-in defaults — `batten init` writes one to edit";

/// The compiled-in default layer: §8's layer 0, as a whole [`Config`].
///
/// Stated **once**, and only where the existing layer 0 does not already state
/// it. `strictness` and `fail_on_warning` are deliberately left `None` here:
/// [`crate::resolve`] supplies their layer-0 values and attributes them to
/// [`crate::resolve::Source::Default`], so restating them here would be a second
/// defaults table that could disagree with the first.
///
/// What this *does* add is the default rule set. An unconfigured `check` that
/// evaluated nothing would exit `0` over every repository on earth — a pass that
/// means "no rule looked", which is precisely the false green this engine exists
/// to refuse. So the defaults ship one repo-agnostic gate (see [`default_rules`])
/// and the zero-config run answers on findings.
///
/// The defaults are the **whole** configuration or none of it. They are not
/// merged into a `batten.toml` that declares no rules: an authority that states
/// its policy has stated it, and folding a rule in underneath would widen a
/// committed policy from the engine — the direction §8 never permits.
///
/// Built from [`Config::declaring_nothing`] rather than beside it, so the delta
/// is the only thing written here and a field added to [`Config`] still fails to
/// compile at the one site that has to decide what it means.
#[must_use]
pub fn defaults() -> Config {
    let mut config = Config::declaring_nothing();
    *config.rules_mut() = default_rules().into();
    config
}

/// The rules a repository gets when it has declared none.
///
/// **One rule, and it has to earn its place twice over**: it must be meaningful
/// in *every* repository (non-negotiable rule 1 — no consumer-specific
/// identifier can appear here), and its finding must be one no project would
/// defend. An unresolved merge conflict is the one shape that qualifies: it is
/// syntactically broken in every language, nobody commits one on purpose, and
/// the pattern is a literal git itself writes.
///
/// A function rather than a `const` because [`Rule`] carries owned `String`s.
/// Written as a literal rather than parsed from an embedded TOML blob: this path
/// cannot fail, so it needs no `expect` (which the workspace lints forbid), and
/// a column added to [`Rule`] fails to compile here rather than being silently
/// absent. [`tests::the_default_rules_pass_the_validator`] holds it to the same
/// validator every committed rule passes.
fn default_rules() -> Vec<Rule> {
    vec![Rule {
        id: "source carry broken".to_owned(),
        kind: crate::config_model::RuleKind::Forbid,
        // Every path, unlike the starter's `**/*/*`. That narrower glob exists
        // to keep the rule off the `batten.toml` that declares it — a `forbid`
        // pattern is a literal, so it appears in its own config — and this layer
        // has no config file to trip over.
        glob: Some("**/*".to_owned()),
        severity: Some(crate::severity::RuleSeverity::Deny),
        scope: crate::preset_catalog::RuleScope::Tree,
        pattern: Some("<<<<<<< ".to_owned()),
        regex: None,
        exclude: None,
        content: None,
        tool: None,
        measures: None,
        counts: None,
        max: None,
        resolves: Vec::new(),
        when_absent: None,
        when_present: None,
        when_value: None,
        while_marker: None,
        while_unpushed: false,
        key_from: None,
        key_base: None,
        key_shape: None,
        max_age: None,
        requires_field: None,
        contains: None,
        unless_contains: None,
        word: None,
        unless_word: None,
        on: None,
        require_via: None,
        requires_key: None,
        reason: None,
        policy_url: None,
        check: None,
        fix: None,
        produces: None,
        exclude_paths: Vec::new(),
        git: Vec::new(),
        refs: Vec::new(),
        ranges: Vec::new(),
        commits: Vec::new(),
        staged: Vec::new(),
        history: Vec::new(),
        tags: Vec::new(),
        git_config: Vec::new(),
        index: Vec::new(),
        state: Vec::new(),
        forge: Vec::new(),
        tools: Vec::new(),
        plan: Vec::new(),
        minted: Vec::new(),
        captured: Vec::new(),
        tasks: Vec::new(),
        extract: Vec::new(),
        frontmatter: Vec::new(),
        landing: Vec::new(),
        symbols: false,
        review: Vec::new(),
        delta_sources: Vec::new(),
        run: None,
        verbatim: None,
        identity_key: None,
        direction: None,
        base: None,
        retires_with: None,
        conserves: None,
        admits_with: None,
        per_file: false,
        format: None,
        node: None,
        derives: None,
        cites: None,
        reads: None,
        module: None,
        bundle: None,
        preset: None,
        // No preset, so no provider to qualify: the default rule is a `forbid`
        // over conflict markers and reads no CI language at all (CLOUD-1625).
        provider: None,
        except: Vec::new(),
        environments: None,
        install_env: Vec::new(),
        gate: None,
        documents: Vec::new(),
        // Unconditional (CLOUD-125): the zero-config layer has no repository
        // shape to declare a precondition against, and a default rule that
        // skipped itself would be the fail-open this engine refuses.
        requires_path: Vec::new(),
        sources: Vec::new(),
        lines: Vec::new(),
        line_sources: Vec::new(),
        invocations: Vec::new(),
        invocation_sources: Vec::new(),
        uses: Vec::new(),
        use_sources: Vec::new(),
        unit_sources: Vec::new(),
        external: Vec::new(),
        predicate_severity: None,
        no_fix_reason: None,
        no_retry_reason: None,
        checks: None,
        checks_any: None,
        key: None,
        trigger: None,
        verdict: None,
        filters: None,
        substitutes: None,
        interprets: None,
        criteria: None,
        tier: None,
    }]
}

/// Load and validate the `batten.toml` at `path`.
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) when the file is missing, malformed,
/// carries an unknown key, or declares an unsupported version. A non-`NotFound`
/// I/O failure propagates as an internal error (→ exit `3`).
pub fn load(cache: &ParseCache, path: &Path) -> Result<Config> {
    load_shared(cache, path).map(std::sync::Arc::unwrap_or_clone)
}

/// [`load`], sharing the remembered parse: for a caller that only reads it.
///
/// THROUGH [`read_text`], so a load of the authority this process already read
/// is the memo's text rather than a second read of the ~1 MB file: the
/// `PostToolUse` capture bound read it again on every call (2026-11-16).
///
/// # Errors
///
/// As [`load`].
pub fn load_shared(cache: &ParseCache, path: &Path) -> Result<std::sync::Arc<Config>> {
    if let Some(warm) = warm_parse(cache, path, &path.display().to_string()) {
        return warm;
    }
    let text = match read_text(cache, path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(UsageError::raise(format!(
                "no config found at {}",
                path.display()
            )));
        }
        Err(err) => return Err(err.into()),
    };
    parse_shared(cache, &text, &path.display().to_string())
}

/// Load the committed authority at `path`, or the compiled-in [`defaults`] when
/// there is none (CLOUD-70).
///
/// The **only** difference from [`load`] is what a missing file means, and the
/// asymmetry is the whole point: absence selects the default layer, invalidity
/// never does. A present file that does not parse, carries an unknown key,
/// declares an unsupported `version`, or demands a newer binary is refused
/// exactly as [`load`] refuses it, and a non-`NotFound` I/O failure still
/// propagates as an internal error (→ exit `3`) — "I could not look" must never
/// resolve to "there was nothing to see".
///
/// [`load`] keeps the strict reading for the callers whose question is different:
/// `doctor` reports a missing authority as a finding, and `trust` compares an
/// unreadable one against [`Config::declaring_nothing`] because deleting the file
/// is the maximal weakening (CLOUD-243) — both would be silently answered wrong
/// by a loader that handed them defaults.
///
/// # Errors
///
/// As [`load`], minus the missing-file case.
pub fn load_authority(cache: &ParseCache, path: &Path) -> Result<(Config, Authority)> {
    load_authority_shared(cache, path)
        .map(|(config, present)| (std::sync::Arc::unwrap_or_clone(config), present))
}

/// [`load_authority`], sharing the remembered parse: for a caller that only
/// reads it.
fn load_authority_shared(
    cache: &ParseCache,
    path: &Path,
) -> Result<(std::sync::Arc<Config>, Authority)> {
    if let Some(warm) = warm_parse(cache, path, &path.display().to_string()) {
        return warm.map(|config| (config, Authority::Present));
    }
    match read_text(cache, path) {
        Ok(text) => Ok((
            parse_shared(cache, &text, &path.display().to_string())?,
            Authority::Present,
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Ok((std::sync::Arc::new(defaults()), Authority::Absent))
        }
        Err(err) => Err(err.into()),
    }
}

/// Where the one committed authority is read from, and what its absence means.
///
/// This is the whole of CLOUD-1228: a verb can be told **which repository**
/// supplies its committed config, separately from the directory it is running
/// in. The two are the same by construction everywhere else, and every
/// `git init`-a-scratch-repo suite is a case where they must differ — writes go
/// to the scratch repo, the grammar comes from the checkout under test.
///
/// **It is not a second authority and must never become one.** Exactly one of
/// the two candidates is read; there is no merge, no fallback chain and no
/// directory walk, so house-style §8's "one committed authority plus raise-only
/// overrides" is unchanged. The layer above it — `batten.local.toml` — still
/// resolves beside the *subject*, because a local raise is a property of the
/// working tree being judged rather than of the policy judging it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuthoritySite {
    /// The file to read.
    pub path: PathBuf,
    /// Whether a missing file is could-not-look rather than [`defaults`].
    ///
    /// The asymmetry is `--config-from`'s, for `--config-from`'s reason: a
    /// caller who *named* where the authority lives asked to be judged by what
    /// that authority declares, so answering with the engine's defaults would
    /// let a caller pointing at an empty directory pick its own policy. An
    /// anchor nobody named keeps CLOUD-70's zero-config onboarding.
    pub required: bool,
}

/// The directory whose `batten.toml` is the authority for a call made at
/// `start` (CLOUD-2532).
///
/// **The working tree's, then the repository's.** A linked worktree is the
/// isolation unit for an agent's branch, and its own `batten.toml` is that
/// branch's authority — so it answers first, from any depth inside the worktree.
/// [`crate::git::repo_root`] resolves a linked worktree to the MAIN checkout
/// (the shared common dir), which is right for per-repository state (CLOUD-164)
/// and was wrong for config: from a worktree subdirectory a call was judged,
/// claimed and probed by whatever branch the main checkout had out, and a fix
/// written into the worktree's own file could not unblock it.
///
/// A worktree that carries no `batten.toml` still falls through to the
/// repository's, which is what `hook_worktree_root.rs`'s bare-worktree case
/// requires: a branch that predates the authority is still governed by it.
///
/// # Errors
///
/// As [`crate::git::repo_root`]: not a directory, not inside a repository, or a
/// layout with no working tree to root.
pub fn authority_root(start: &Path) -> Result<PathBuf> {
    crate::git::authority_root(start, CONFIG_FILE)
}

/// The authority as resolved from the directory `here` rather than the working
/// directory, so an in-process caller resolves what a child spawned in `here`
/// would: `here` itself when it carries [`CONFIG_FILE`], else
/// [`authority_root`], else `here`.
#[must_use]
pub fn anchor_at(here: &Path) -> PathBuf {
    if here.join(CONFIG_FILE).is_file() {
        return here.to_path_buf();
    }
    // The worktree's own authority before the repository's (CLOUD-2532): from a
    // linked worktree's subdirectory, `repo_root` alone is the MAIN checkout.
    authority_root(here).unwrap_or_else(|_| here.to_path_buf())
}

/// Locate the one committed authority for a run anchored at `anchor`.
///
/// `config_in` is `--config-in <dir>`, when passed. It names a **directory**,
/// which is what distinguishes it from `--config-from <ref>`: a ref is resolved
/// *within* the discovered repository, so in a scratch repo there is no ref to
/// name and the flag that already exists cannot reach this case.
#[must_use]
pub fn authority_site(anchor: &Path, config_in: Option<&Path>) -> AuthoritySite {
    match config_in {
        Some(dir) => AuthoritySite {
            path: dir.join(CONFIG_FILE),
            required: true,
        },
        None => AuthoritySite {
            path: anchor.join(CONFIG_FILE),
            required: false,
        },
    }
}

/// Load the committed authority from a [`authority_site`].
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) when the site is `required` and the
/// file is not there — the could-not-look answer §5 asks for, never a clean
/// verdict — and otherwise exactly as [`load_authority`].
pub fn load_site(cache: &ParseCache, site: &AuthoritySite) -> Result<(Config, Authority)> {
    load_site_shared(cache, site)
        .map(|(config, present)| (std::sync::Arc::unwrap_or_clone(config), present))
}

/// [`load_site`], sharing the remembered parse: for a caller that only reads it,
/// through `cache` — the run's — and so through the run's filesystem (AU26,
/// AU31).
///
/// # Errors
///
/// As [`load_site`].
pub fn load_site_shared(
    cache: &ParseCache,
    site: &AuthoritySite,
) -> Result<(std::sync::Arc<Config>, Authority)> {
    let is_file = cache
        .files()
        .meta(&site.path)
        .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File);
    if site.required && !is_file {
        return Err(UsageError::raise(format!(
            "no {} in the named config directory ({}), so the committed authority \
             could not be read at all — which is not the same as reading one that \
             declares nothing",
            CONFIG_FILE,
            site.path.parent().unwrap_or(&site.path).display()
        )));
    }
    load_authority_shared(cache, &site.path)
}

/// Load an *override* layer, without the [`Config::min_batten_version`] gate.
///
/// See [`parse_override`] for why the override layer is ungated.
///
/// # Errors
///
/// As [`load`], minus the version gate.
pub fn load_override(files: &dyn crate::fsio::files::Files, path: &Path) -> Result<OverrideConfig> {
    parse_override(files, &read(files, path)?, &path.display().to_string())
}

/// Read a config file through the run's filesystem, mapping a missing file to
/// a [`UsageError`] and any other I/O failure to an internal error (→ exit `3`).
fn read(files: &dyn crate::fsio::files::Files, path: &Path) -> Result<String> {
    match files.source_text(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(UsageError::raise(format!(
            "no config found at {}",
            path.display()
        ))),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {

    use super::*;
    #[cfg(test)]
    use crate::error::UsageError;

    /// Fails by: deriving before reading (CLOUD-1876). A source with no
    /// committed schema beside it answers `false` without paying for a
    /// derivation; the count lives on the value this case owns (AU26).
    #[test]
    fn a_failing_load_with_no_committed_schema_derives_nothing() {
        let derivation = SchemaDerivation::new();
        let behind = behind_by(
            &crate::fsio::files::Memory::new(),
            &derivation,
            "/batten-case-no-such-tree/batten.toml",
            "version = 1\nnot_a_key = true\n",
        );
        assert!(!behind, "no sibling schema, so not behind");
        assert_eq!(derivation.derivations(), 0, "read first, derive never");
    }

    /// `forge` as the whole document reads it, and as [`forge_text`]'s slice
    /// reads it.
    fn forge_both_ways(text: &str) -> (Option<toml::Value>, Option<toml::Value>) {
        let whole: toml::Table = toml::from_str(text).expect("the whole document parses");
        let slice: toml::Table = toml::from_str(&forge_text(text)).expect("the slice parses");
        (whole.get("forge").cloned(), slice.get("forge").cloned())
    }

    /// Fails by: the one-pass counter disagreeing with `str::matches`, the
    /// spelling it replaced, on any run length or mix of the two quotes.
    #[test]
    fn triple_quotes_counts_what_matches_counted() {
        for line in [
            "",
            "'",
            "''",
            "'''",
            "''''",
            "'''''",
            "''''''",
            "a = '''x'''",
            r#"b = """y""""#,
            r#"'''"""'''"#,
            r#"""''"""#,
            "plain = \"value\"",
            r#""'''""#,
        ] {
            assert_eq!(
                triple_quotes(line),
                (line.matches("'''").count(), line.matches("\"\"\"").count()),
                "{line:?}"
            );
        }
    }

    /// Fails by: the slice dropping or changing any part of the real
    /// authority's `forge` (CLOUD-3139). Embedded at compile time, so the case
    /// judges the authority this build was made from and reads nothing.
    #[test]
    fn the_forge_slice_reads_the_authoritys_forge_exactly() {
        let (whole, slice) = forge_both_ways(include_str!("../../../batten.toml"));
        assert!(whole.is_some(), "premise: the authority declares a forge");
        assert_eq!(whole, slice);
    }

    /// Fails by: an inline root `forge`, a `[forge.*]` subtable, or a header
    /// lookalike inside a multi-line string reading differently through the
    /// slice.
    #[test]
    fn the_forge_slice_keeps_root_keys_and_skips_headers_inside_strings() {
        let inline = "version = 1\nforge = { kind = \"x\" }\n\n[other]\nk = 1\n";
        let (whole, slice) = forge_both_ways(inline);
        assert!(whole.is_some());
        assert_eq!(whole, slice, "an inline root forge");

        let hidden = "version = 1\n\n[other]\nnote = '''\n[forge]\nkind = \"fake\"\n'''\n\n[forge]\nkind = \"real\"\n\n[forge.sub]\na = 1\n\n[after]\nb = 2\n";
        let (whole, slice) = forge_both_ways(hidden);
        assert_eq!(whole, slice, "a [forge] inside a string is content");
        assert_eq!(
            slice
                .as_ref()
                .and_then(|f| f.get("kind"))
                .and_then(toml::Value::as_str),
            Some("real")
        );
    }

    // --- `[perf]` and the version floor --------------------------------------

    fn latency(runs: u32, loose_factor: u64) -> Perf {
        Perf {
            exempt: None,
            latency: Some(PerfLatency {
                command: vec!["cargo".to_owned()],
                runs,
                budget_seconds: 10,
                slack_seconds: 1,
                loose_factor,
            }),
        }
    }

    #[test]
    fn a_perf_table_that_would_decide_nothing_is_refused_at_load() {
        assert!(latency(1, 1).validate().is_ok());
        assert!(latency(0, 1).validate().is_err(), "zero runs");
        assert!(latency(1, 0).validate().is_err(), "zero loose factor");
        let mut unnamed = latency(1, 1);
        unnamed.latency.as_mut().unwrap().command = vec![" ".to_owned()];
        assert!(unnamed.validate().is_err(), "no program to time");
    }

    #[test]
    fn the_floor_is_owed_only_for_a_release_adding_a_column_it_does_not_name() {
        let set = |keys: &[&str]| -> std::collections::BTreeSet<String> {
            keys.iter().map(|key| (*key).to_owned()).collect()
        };
        assert_eq!(
            additions_since(&set(&["a", "b"]), &set(&["a", "b", "c", "d"])),
            vec!["c".to_owned(), "d".to_owned()]
        );
        assert!(additions_since(&set(&["a"]), &set(&["a"])).is_empty());
        let added = ["c".to_owned()];
        assert!(floor_owed(&added, Some("0.0.1"), "0.0.2"));
        assert!(floor_owed(&added, None, "0.0.2"));
        assert!(!floor_owed(&added, Some("0.0.2"), "0.0.2"));
        assert!(!floor_owed(&[], Some("0.0.1"), "0.0.2"));
    }

    #[test]
    fn a_floor_above_this_build_is_read_off_the_raw_document() {
        let running = semver::Version::parse(VERSION).unwrap();
        let next = format!("{}.{}.{}", running.major, running.minor, running.patch + 1);
        assert!(build_is_below(&next));
        assert!(!build_is_below(VERSION), "equal is not below");
        assert!(!build_is_below("0.0.0"));
        assert!(!build_is_below("not a version"));
        assert!(floor_is_above_this_build(&format!(
            "min_batten_version = \"{next}\"\n[[rule]]\nunknown = 1\n"
        )));
        assert!(!floor_is_above_this_build(&format!(
            "min_batten_version = \"{VERSION}\"\n"
        )));
        assert!(!floor_is_above_this_build("[unclosed"));
    }

    #[test]
    fn a_dev_build_is_below_its_release_floor_and_build_metadata_is_not_a_floor() {
        let dev = "0.0.221-dev.pr1.20261124T050057Z+3f9c2a1b7d04";
        assert!(version_is_below(dev, "0.0.221"));
        assert!(!version_is_below(dev, "0.0.220"));
        assert!(!version_is_below("1.0.0+a", "1.0.0+b"));
        assert!(!version_is_below("1.0.0", "1.0.0+b"));
        assert!(!version_is_below("1.0.0", "not a version"));
    }

    #[test]
    fn only_a_variant_this_build_lacks_reads_as_an_unknown_variant() {
        #[derive(serde::Deserialize)]
        enum Kind {
            Known,
        }
        #[derive(serde::Deserialize)]
        struct Row {
            kind: Kind,
        }
        assert!(
            toml::from_str::<Row>("kind = \"Known\"\n")
                .is_ok_and(|row| matches!(row.kind, Kind::Known))
        );
        let variant = toml::from_str::<Row>("kind = \"Unknown\"\n").err().unwrap();
        assert!(is_unknown_variant(&variant), "{variant}");
        let shape = toml::from_str::<Row>("kind = 1\n").err().unwrap();
        assert!(!is_unknown_variant(&shape), "{shape}");
    }

    // --- the text meter and the schema caps (CLOUD-1642) --------------------

    #[derive(serde::Serialize)]
    enum MeteredShape {
        New(String),
        Pair(String, String),
        Named { text: String },
    }

    #[derive(serde::Serialize)]
    struct MeteredTwo(String, String);

    #[derive(serde::Serialize)]
    struct MeteredRow {
        list: Vec<String>,
        pair: (String, String),
        two: MeteredTwo,
        map: std::collections::BTreeMap<String, String>,
        shapes: Vec<MeteredShape>,
        reason: String,
    }

    fn metered_row(long: &str, reason: &str) -> MeteredRow {
        MeteredRow {
            list: vec!["a".to_owned(), long.to_owned()],
            pair: ("a".to_owned(), long.to_owned()),
            two: MeteredTwo("a".to_owned(), long.to_owned()),
            map: std::collections::BTreeMap::from([("k".to_owned(), long.to_owned())]),
            shapes: vec![
                MeteredShape::New(long.to_owned()),
                MeteredShape::Pair("a".to_owned(), long.to_owned()),
                MeteredShape::Named {
                    text: long.to_owned(),
                },
            ],
            reason: reason.to_owned(),
        }
    }

    /// Every composite the meter walks restores its path on the way out, so a
    /// censused column after them is still held to its own tier.
    #[test]
    fn a_censused_column_after_every_composite_keeps_its_own_cap() {
        let reason = "r".repeat(REMEDY_MAX + 1);
        assert_eq!(
            text_offenders("rule", &vec![metered_row("short", &reason)]),
            vec![format!(
                "rule[0].reason {} over {REMEDY_MAX}",
                REMEDY_MAX + 1
            )]
        );
    }

    /// A long string is found inside every composite, under a pointer naming
    /// its element index, map key and variant.
    #[test]
    fn a_long_string_is_found_inside_every_composite_by_pointer() {
        let long = "x".repeat(TEXT_MAX + 1);
        let over = format!("{} over {TEXT_MAX}", TEXT_MAX + 1);
        let expected: Vec<String> = [
            "rule[0].list[1]",
            "rule[0].pair[1]",
            "rule[0].two[1]",
            "rule[0].map.k",
            "rule[0].shapes[0].New",
            "rule[0].shapes[1].Pair[1]",
            "rule[0].shapes[2].Named.text",
        ]
        .iter()
        .map(|at| format!("{at} {over}"))
        .collect();
        assert_eq!(
            text_offenders("rule", &vec![metered_row(&long, "short")]),
            expected
        );
    }

    /// A value the meter cannot walk is loud, naming why, never a clean list.
    #[test]
    fn an_unmeterable_value_says_why() {
        struct Failing;
        impl serde::Serialize for Failing {
            fn serialize<S: serde::Serializer>(
                &self,
                _: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("boom"))
            }
        }
        let found = text_offenders("rule", &Failing);
        assert_eq!(found, vec!["rule unmeterable (boom)".to_owned()]);
    }

    fn capped(schema: batten_facts::json::Value) -> Result<batten_facts::json::Value> {
        let mut schema = schemars::Schema::try_from(schema).unwrap();
        cap_text_leaves(&mut schema)?;
        Ok(schema.as_value().clone())
    }

    /// A text leaf gets its column's cap wherever the schema reaches it; an
    /// enumerated or non-text one gets none; a `$def` two caps reach is refused.
    #[test]
    fn every_text_leaf_is_capped_by_the_column_it_is_reached_as() {
        let row = batten_facts::json::json!({
            "type": "object",
            "properties": {
                "reason": {"type": "string"},
                "n": {"type": "integer"},
                "kind": {"type": "string", "enum": ["a"]},
                "fixed": {"type": "string", "const": "a"}
            }
        });
        let out = capped(batten_facts::json::json!({
            "type": "object",
            "properties": {
                "rule": {"type": "array", "items": {"$ref": "#/$defs/Row"}},
                "both": {"type": ["string", "null"]},
                "map": {"type": "object", "additionalProperties": {"type": "string"}},
                "pat": {"type": "object", "patternProperties": {"^x": {"type": "string"}}},
                "tuple": {"type": "array", "prefixItems": [{"type": "string"}]},
                "old": {"type": "array", "items": [{"type": "string"}]},
                "count": {"type": ["integer", "null"]},
                "nested": {"$ref": "#/$defs/Outer"}
            },
            "$defs": {
                "Row": row,
                "Outer": {"type": "object", "properties": {"inner": {"$ref": "#/$defs/Leaf"}}},
                "Leaf": {"type": "string"}
            }
        }))
        .unwrap();
        let cap = |pointer: &str| {
            out.pointer(pointer)
                .and_then(batten_facts::json::Value::as_u64)
        };
        let max = |limit: usize| Some(u64::try_from(limit).unwrap());
        assert_eq!(
            cap("/$defs/Row/properties/reason/maxLength"),
            max(REMEDY_MAX)
        );
        assert_eq!(cap("/properties/both/maxLength"), max(TEXT_MAX));
        assert_eq!(
            cap("/properties/map/additionalProperties/maxLength"),
            max(TEXT_MAX)
        );
        assert_eq!(
            cap("/properties/pat/patternProperties/^x/maxLength"),
            max(TEXT_MAX)
        );
        assert_eq!(
            cap("/properties/tuple/prefixItems/0/maxLength"),
            max(TEXT_MAX)
        );
        assert_eq!(cap("/properties/old/items/0/maxLength"), max(TEXT_MAX));
        for none in ["n", "kind", "fixed"] {
            assert_eq!(
                cap(&format!("/$defs/Row/properties/{none}/maxLength")),
                None,
                "{none}"
            );
        }
        assert_eq!(cap("/properties/rule/maxLength"), None);
        assert_eq!(cap("/properties/count/maxLength"), None, "no string arm");
        assert!(
            cap("/$defs/Leaf/maxLength").is_some(),
            "a `$def` reached through another"
        );

        let twice = capped(batten_facts::json::json!({
            "type": "object",
            "properties": {
                "rule": {"type": "array", "items": {"$ref": "#/$defs/Row"}},
                "waiver": {"type": "array", "items": {"$ref": "#/$defs/Row"}}
            },
            "$defs": {"Row": {"type": "object", "properties": {"reason": {"type": "string"}}}}
        }));
        assert!(twice.is_err(), "one `$def` cannot carry two caps");
    }

    // --- the line scanner `prune_unresolvable` localises a fault with --------

    /// A header as `(is_row, name)`, since [`Header`] carries no `Debug`.
    fn shape(line: &str) -> Option<(bool, &str)> {
        header_of(line).map(|header| (header.is_row(), header.name()))
    }

    #[test]
    fn a_header_is_a_bracketed_name_with_nothing_but_a_comment_after_it() {
        assert_eq!(shape("[a]"), Some((false, "a")));
        assert_eq!(shape("  [[ a.b ]]  # note"), Some((true, "a.b")));
        assert_eq!(shape("[\"x]y\"]"), Some((false, "\"x]y\"")));
        assert_eq!(shape("['x]y']"), Some((false, "'x]y'")));
        assert_eq!(shape("[\"ab\\\"]\"]"), Some((false, "\"ab\\\"]\"")));
        // An escape far enough in that skipping it by doubling runs off the end.
        assert_eq!(shape("[a.\"xx\\\"]\"]"), Some((false, "a.\"xx\\\"]\"")));
        assert_eq!(shape("[a] x = 1"), None);
        assert_eq!(shape("[ ]"), None);
        assert_eq!(shape("a = [1]"), None);
        assert_eq!(shape("[unclosed"), None);
    }

    #[test]
    fn a_single_line_string_is_skipped_to_just_past_its_close() {
        assert_eq!(skip_basic(b"ab\\\"c\"d", 0), 6);
        assert_eq!(skip_basic(b"abcd\\\"e\"z", 0), 8);
        assert_eq!(skip_basic(b"abc", 0), 3);
        assert_eq!(skip_literal(b"ab\\'c", 0), 4);
        assert_eq!(skip_literal(b"x'ab'c", 2), 5);
        assert_eq!(skip_literal(b"abc", 0), 3);
    }

    #[test]
    fn a_scan_counts_brackets_outside_strings_and_comments() {
        let start = Cursor::START;
        let code = |depth| Cursor {
            state: Lex::Code,
            depth,
        };
        assert!(start.is_structural());
        assert!(!code(1).is_structural());
        assert!(scan_line("a = [1, {b = 2}", start) == code(1));
        assert!(scan_line("a = 1]]", code(1)) == code(0));
        assert!(scan_line("x = \"[\\\"[\" # [ {", start) == start);
        assert!(scan_line("x = '[' + '{'", start) == start);
        let literal = scan_line("s = '''", start);
        assert!(literal.state == Lex::MultiLiteral && !literal.is_structural());
        assert!(scan_line("[ still ''' [", literal) == code(1));
        let basic = scan_line("d = \"\"\"", start);
        assert!(basic.state == Lex::MultiBasic);
        assert!(scan_line("x\\\"\"\" y\"\"\"", basic) == start);
        assert!(scan_line("x\\\"\"\" [\"\"\" [", basic) == code(1));
        // A multi-line string opened and closed mid-line leaves the bracket after
        // it counted.
        assert!(scan_line("abc\"\"\"x\"\"\"[", start) == code(1));
        assert!(scan_line("abc'''x'''[", start) == code(1));
    }

    #[test]
    fn a_declared_vocabulary_holds_rule_ids_to_the_grammar_except_on_a_compared_base() {
        let text = "version = 1\n[vocabulary]\nsubject = [{ word = \"x\", gloss = \"g\" }]\n\
                    action = [{ word = \"y\", gloss = \"g\" }]\n\
                    condition = [{ word = \"z\", gloss = \"g\" }]\n\
                    [[verdict]]\nid = \"x y z\"\ngloss = \"g\"\nclass = \"c\"\n\
                    route = [{ id = \"x y z\", kind = \"command\", target = \"mise run x\" }]\n\
                    [[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n\
                    pattern = \"TODO\"\nseverity = \"deny\"\n";
        assert!(parse_ungated_with(&ParseCache::off(), text, "test", Grammar::Enforced).is_err());
        let skewed = parse_ungated_with(&ParseCache::off(), text, "test", Grammar::Skewed);
        assert!(skewed.is_ok(), "{:#}", skewed.unwrap_err());
    }

    #[test]
    fn a_prune_drops_a_settings_key_and_an_emptied_dotted_holder() {
        let key = prune_unresolvable::<Config>("version = 1\n[capture]\nno_such_key = 1\n", false);
        assert!(key.config.is_some(), "the key goes, the file loads");
        assert_eq!(key.dropped.len(), 1);
        assert_eq!(key.dropped[0].row_index(), None);
        let husk =
            prune_unresolvable::<Config>("version = 1\n[[hook.handler]]\nbogus = 1\n", false);
        assert!(
            husk.config.is_some(),
            "the emptied `hook` goes with its row"
        );
        assert_eq!(husk.dropped.len(), 1);
    }

    /// A blank that TRUNCATES at the unit rather than blanking it: the
    /// desynchronised scan the exactness guards exist for, which still leaves
    /// valid TOML behind.
    fn truncating(text: &mut String, at: usize, _end: usize) {
        text.truncate(at);
    }

    #[test]
    fn a_desynchronised_blank_abandons_the_prune_rather_than_trusting_it() {
        let tail = "[[verdict]]\nid = \"x y z\"\ngloss = \"g\"\nclass = \"c\"\n\
                    route = [{ id = \"x y z\", kind = \"command\", target = \"mise run x\" }]\n";
        for unit in [
            "[capture]\nno_such_key = 1\n",
            "[[hook.handler]]\nbogus = 1\n",
        ] {
            let source = format!("version = 1\n{unit}{tail}");
            assert!(
                prune_with::<Config>(&source, false, blank).config.is_some(),
                "{unit}: the honest blank drops the unit"
            );
            let pruned = prune_with::<Config>(&source, false, truncating);
            assert!(pruned.config.is_none(), "{unit}: a truncation was trusted");
            assert!(pruned.dropped.is_empty(), "{unit}");
        }
    }

    /// A row's position in the live array is its ordinal less the drops before
    /// it in ITS OWN section, whichever section the loop reaches first.
    #[test]
    fn a_prune_shifts_a_row_only_by_its_own_section_s_earlier_drops() {
        let verdict =
            |extra: &str| format!("[[verdict]]\nid = \"v\"\ngloss = \"g\"\nclass = \"c\"\n{extra}");
        let rule = |extra: &str| {
            format!(
                "[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"*\"\npattern = \"x\"\n\
                 severity = \"deny\"\n{extra}"
            )
        };
        let source = format!(
            "version = 1\n{}{}{}{}{}",
            verdict("bogus = 1\n"),
            verdict(""),
            verdict("bogus = 1\n"),
            rule(""),
            rule("bogus = 1\n"),
        );
        let pruned = prune_unresolvable::<Config>(&source, false);
        let config = pruned.config.expect("every unreadable row is dropped");
        assert_eq!(pruned.dropped.len(), 3);
        assert_eq!(
            (config.verdicts_raw().len(), config.rules_raw().len()),
            (1, 1)
        );
    }

    #[test]
    fn a_prune_stops_at_its_ceiling() {
        let mut source = String::from("version = 1\n");
        for _ in 0..=UNRESOLVABLE_CEILING {
            source.push_str("[[rule]]\nbogus = 1\n");
        }
        let pruned = prune_unresolvable::<Config>(&source, false);
        assert!(pruned.config.is_none());
        assert_eq!(pruned.dropped.len(), UNRESOLVABLE_CEILING);
    }

    #[test]
    fn a_rule_id_is_left_as_written_without_a_vocabulary() {
        let text = "version = 1\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"*\"\n\
                    pattern = \"x\"\nseverity = \"deny\"\n";
        assert_eq!(
            parse(&ParseCache::off(), text, "test").unwrap().rules_raw()[0].id,
            "no-todo"
        );
    }

    /// A remedy naming a declared step or step group resolves (CLOUD-3129), and
    /// one naming neither still does not. Fails by: the resolver reading only
    /// the rule table, which refused every `batten step run <id>` remedy.
    #[test]
    fn a_remedy_naming_a_declared_step_or_group_resolves() {
        let config = |remedy: &str| -> Config {
            toml::from_str(&format!(
                "version = 1\n[[step]]\nid = \"lint\"\ngroup = \"ci\"\nrun = [\"true\"]\n\
                 [[redirect]]\nglob = \"x/**\"\nmutation = \"run {remedy}\"\n"
            ))
            .unwrap()
        };
        assert!(validate_remedy_tables(&config("`batten step run lint`")).is_ok());
        assert!(validate_remedy_tables(&config("`batten step graph run ci`")).is_ok());
        assert!(validate_remedy_tables(&config("`batten step run nonesuch`")).is_err());
    }

    #[test]
    fn a_minimum_version_that_will_not_parse_is_refused() {
        let config = |floor: &str| -> Config {
            toml::from_str(&format!("version = 1\nmin_batten_version = \"{floor}\"\n")).unwrap()
        };
        assert!(
            check_min_version(
                &crate::config::ParseCache::off(),
                &config("not a version"),
                "test"
            )
            .is_err()
        );
        assert!(
            check_min_version(&crate::config::ParseCache::off(), &config("0.0.0"), "test").is_ok()
        );
    }

    #[test]
    fn a_named_site_is_required_an_anchor_is_not_and_a_directory_is_not_a_file() {
        let cache = held_cache();
        let dir = Path::new(HELD_ROOT).join("config-load-site");
        let absent = |required| AuthoritySite {
            path: dir.join("absent").join(CONFIG_FILE),
            required,
        };
        assert!(matches!(
            load_site_shared(&cache, &absent(false)),
            Ok((_, Authority::Absent))
        ));
        assert!(load_site_shared(&cache, &absent(true)).is_err());
        let present = AuthoritySite {
            path: dir.join(CONFIG_FILE),
            required: true,
        };
        write_on(&cache, &present.path, "version = 1\n");
        assert!(matches!(
            load_site_shared(&cache, &present),
            Ok((_, Authority::Present))
        ));
        // Could-not-look is never defaults, and never a usage error either.
        assert!(load_authority_shared(&cache, &dir).is_err());
        let unreadable = load_override(cache.files(), &dir).unwrap_err();
        assert!(
            unreadable.downcast_ref::<UsageError>().is_none(),
            "{unreadable:#}"
        );
        assert!(
            load_override(cache.files(), &dir.join("absent.toml"))
                .unwrap_err()
                .downcast_ref::<UsageError>()
                .is_some()
        );
    }

    #[test]
    fn the_parse_cache_answers_only_once_it_is_switched_on() {
        // The case's own value, filed in its own store and OFF until the case
        // switches it (AU26): no other case's switch reaches it.
        let cache = ParseCache {
            state: std::sync::Arc::new(State::new(false)),
            ..held_cache()
        };
        let entry = parse_cache_path(&cache, "batten.toml").expect("the case's own directory");
        assert!(
            entry.starts_with(Path::new(HELD_ROOT).join("state")),
            "{}",
            entry.display()
        );
        assert_eq!(
            entry.extension().and_then(std::ffi::OsStr::to_str),
            Some("cfg")
        );
        let text = "version = 1\n# switched\n";
        parse_remembered_with(&cache, text, "batten.toml", false).unwrap();
        assert!(
            matches!(
                forge_from_cache(&cache, text, "batten.toml"),
                CachedForge::Missed
            ),
            "off, even when remembered"
        );
        cache.switch_on();
        assert!(matches!(
            forge_from_cache(&cache, text, "batten.toml"),
            CachedForge::Held(_)
        ));
    }

    /// A parse the cache remembers is filed in the run's own unit stores
    /// (AU31): a second run over the same directory, holding its own stores,
    /// never reads it — one filed on the disk would answer both.
    #[test]
    fn a_remembered_parse_is_filed_in_the_runs_own_stores() {
        let ours = held_cache();
        let text = "version = 1\n# filed in our own stores\n";
        parse_remembered_with(&ours, text, "batten.toml", true).unwrap();
        assert!(
            matches!(
                forge_from_cache(&ours, text, "batten.toml"),
                CachedForge::Held(_)
            ),
            "premise: the run that filed the parse reads it back"
        );
        let theirs = held_cache();
        assert!(
            matches!(
                forge_from_cache(&theirs, text, "batten.toml"),
                CachedForge::Missed
            ),
            "another run's stores hold none of this run's parses"
        );
    }

    /// Where a held cache's filesystem keeps a case's authorities.
    const HELD_ROOT: &str = "/batten-config-case";

    /// THE CASE'S OWN PARSE CACHE (AU31): on, its entries in an in-memory unit
    /// store (redb's `InMemoryBackend`) and its authorities on an in-memory
    /// filesystem (`vfs`'s `MemoryFS`) — shared with no other case, and on no
    /// disk.
    fn held_cache() -> ParseCache {
        super::ParseCache::at(&Path::new(HELD_ROOT).join("state"))
            .with_files(std::sync::Arc::new(crate::fsio::files::Memory::new()))
            .with_stores(std::sync::Arc::new(
                batten_facts::unit_store::InMemory::default(),
            ))
            .with_clock(batten_ambient::clock::Clock::fake_at(
                batten_ambient::clock::real::wall(),
            ))
    }

    /// Set the case's own clock to `at` (AU30): the fake its cache carries.
    fn clock_at(cache: &ParseCache, at: std::time::SystemTime) {
        assert!(cache.clock().set(at), "premise: the case's clock is a fake");
    }

    /// `path`'s stamp, as the case's filesystem reports it.
    fn stamp_of(cache: &ParseCache, path: &Path) -> Option<crate::cache::Stamp> {
        crate::cache::stamp_in(cache.files(), path)
    }

    /// Write `text` at `path` on `cache`'s filesystem, its directory made first.
    fn write_on(cache: &ParseCache, path: &Path, text: &str) {
        let files = cache.files();
        files
            .create_dir_all(path.parent().expect("a path in a directory"))
            .expect("the authority's directory");
        files.replace(path, text.as_bytes()).expect("the authority");
    }

    /// An authority on the case's own filesystem, its canonical name, and an
    /// instant an hour past its write — clear of its racy window.
    fn digested_authority(
        cache: &ParseCache,
        name: &str,
    ) -> (std::path::PathBuf, String, std::time::SystemTime) {
        let path = Path::new(HELD_ROOT).join(name).join(CONFIG_FILE);
        write_on(cache, &path, "version = 1\n");
        let named = canonical_source(cache, &path.to_string_lossy());
        let later = batten_ambient::clock::real::wall() + std::time::Duration::from_hours(1);
        (path, named, later)
    }

    /// Plant `digest` as `named`'s record beside stamp `fields`, as
    /// [`record_digest`] writes one clear of its racy window.
    fn plant_digest(cache: &ParseCache, named: &str, fields: &str, digest: &[u8; 32]) {
        let hex = blake3::Hash::from(*digest).to_hex();
        write_entry(
            cache,
            &digest_path(cache, named).unwrap(),
            &digest_key(named),
            format!("{fields}\n{hex}").as_bytes(),
        );
    }

    /// Forget both of `cache`'s read memos, so the next read answers from disk.
    fn forget_reads(cache: &ParseCache) {
        *cache.state.last_text.lock().unwrap() = None;
        *cache.state.last_digest.lock().unwrap() = None;
    }

    /// [`read_text`] with the clock reading `at`.
    fn read_at(
        cache: &ParseCache,
        path: &Path,
        at: std::time::SystemTime,
    ) -> std::sync::Arc<String> {
        clock_at(cache, at);
        read_text(cache, path).unwrap()
    }

    /// Fails by: a second declaration over unchanged bytes slicing the whole
    /// authority again — `exec`'s per-call cost, which no full parse ever
    /// cached for it (CLOUD-2904).
    #[test]
    fn an_unchanged_authority_is_sliced_for_its_forge_once() {
        let cache = held_cache();
        let (path, _, later) = digested_authority(&cache, "config-forge-slice-once");
        let dir = path.parent().unwrap().to_path_buf();
        let slices = || {
            cache
                .state
                .forge_slices
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let before = slices();
        clock_at(&cache, later);
        let _first = declared_forge(&cache, &dir);
        assert_eq!(
            slices(),
            before + 1,
            "premise: the first declaration slices"
        );
        forget_reads(&cache);
        let _second = declared_forge(&cache, &dir);
        if cfg!(unix) {
            assert_eq!(slices(), before + 1, "the second answered from the cache");
        }
    }

    /// A CACHE OWNING NO DIRECTORY FILES ITS ENTRIES UNDER THE RUN'S STATE ROOT
    /// (27 Dec, CLOUD-2904 AU30), whatever the process's says.
    ///
    /// Fails by: `entry_for` placing the entry under the process's state root.
    #[test]
    fn an_entry_is_under_the_runs_state_root() {
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let process =
            batten_ambient::host::HostEnv::default().set("XDG_DATA_HOME", "/process/data");
        let cache = ParseCache::off().with_host_env(run);
        let entry = batten_ambient::host::with_env(process, || entry_for(&cache, "named", "cfg"))
            .expect("an entry path");
        assert!(
            entry.starts_with("/run/data"),
            "the entry is under the run's state root: {}",
            entry.display()
        );
    }

    /// CLOUD-2608: a recorded digest is what keys an unchanged authority — a
    /// planted one comes back, which no hash of the bytes could give.
    #[test]
    fn an_unchanged_authority_is_keyed_by_its_recorded_digest() {
        let cache = held_cache();
        let (path, named, later) = digested_authority(&cache, "config-digest-believed");
        read_at(&cache, &path, later);
        let planted = [7_u8; 32];
        let fields = stamp_of(&cache, &path).unwrap().fields;
        plant_digest(&cache, &named, &fields, &planted);
        forget_reads(&cache);
        let text = read_at(&cache, &path, later);
        let expected = if cfg!(unix) {
            planted
        } else {
            *blake3::hash(text.as_bytes()).as_bytes()
        };
        assert_eq!(held_digest(&cache, &text, &named), Some(expected));
    }

    /// A believed authority whose parse the cache holds under `planted`, a digest
    /// no hash of its bytes gives, with a `[forge]` table its text does not
    /// carry: an answer carrying that table was read without the text.
    fn planted_parse(cache: &ParseCache, name: &str) -> std::path::PathBuf {
        let (path, named, later) = digested_authority(cache, name);
        read_at(cache, &path, later);
        let planted = [9_u8; 32];
        let stamp = stamp_of(cache, &path).unwrap();
        let at = later.duration_since(std::time::UNIX_EPOCH).unwrap();
        record_digest(cache, &named, (&stamp, at), &planted, true);
        let parse = parse_ungated(
            cache,
            "version = 1\n\n[forge]\ncredential_names = [\"BATTEN_FORGE_WARM\"]\n",
            "planted.toml",
        )
        .unwrap();
        write_cached_parse(
            cache,
            &entry_for(cache, &named, "cfg").unwrap(),
            &parse_cache_key_as(&named, &planted),
            &parse,
        );
        forget_reads(cache);
        *cache.state.last_parse.lock().unwrap() = None;
        path
    }

    /// 2026-11-16: an authority whose digest its stamp names is answered from
    /// the parse cache without reading its text — the planted parse comes back,
    /// which no read of the file could give.
    #[test]
    fn a_believed_authority_loads_without_reading_its_text() {
        let cache = held_cache();
        let path = planted_parse(&cache, "config-warm-load");
        let loaded = load_shared(&cache, &path).unwrap();
        let expected = cfg!(unix).then(|| vec![String::from("BATTEN_FORGE_WARM")]);
        assert_eq!(
            loaded
                .forge_raw()
                .as_ref()
                .map(|forge| forge.credential_names.clone()),
            expected
        );
    }

    /// The prologue's `[forge]` read takes the same unread parse.
    #[test]
    fn a_believed_authority_declares_its_forge_without_reading_its_text() {
        let cache = held_cache();
        let path = planted_parse(&cache, "config-warm-declare");
        let declared = declared_forge(&cache, path.parent().unwrap());
        let expected = cfg!(unix).then(|| vec![String::from("BATTEN_FORGE_WARM")]);
        assert_eq!(declared.map(|forge| forge.credential_names), expected);
    }

    /// The head is the top-level lines and stops at the first table header,
    /// where [`crate::engine::declared`] stops reading.
    #[test]
    fn a_configs_head_is_its_lines_before_the_first_table() {
        let cache = held_cache();
        let files = cache.files();
        let path = Path::new(HELD_ROOT).join("config-head").join(CONFIG_FILE);
        write_on(
            &cache,
            &path,
            "version = 1\nengine = \"x\"\n  [forge]\nengine = \"y\"\n",
        );
        assert_eq!(
            read_head_in(files, &path).unwrap(),
            "version = 1\nengine = \"x\"\n"
        );
        write_on(&cache, &path, "version = 1\n");
        assert_eq!(
            read_head_in(files, &path).unwrap(),
            "version = 1\n",
            "no table: all of it"
        );
    }

    /// An edit after the record moves the stamp, so the new bytes are hashed.
    #[test]
    fn an_edited_authority_is_hashed_again() {
        let cache = held_cache();
        let (path, named, later) = digested_authority(&cache, "config-digest-edited");
        read_at(&cache, &path, later);
        write_on(&cache, &path, "version = 1\n# edited\n");
        forget_reads(&cache);
        let text = read_at(&cache, &path, later);
        assert_eq!(
            held_digest(&cache, &text, &named),
            Some(*blake3::hash(b"version = 1\n# edited\n").as_bytes())
        );
    }

    /// A wanted digest read clear of the racy window is recorded beside its
    /// stamp, and one not wanted is not, whatever the clock says.
    ///
    /// Fails by: the `wanted` test inverted or dropped, so a fresh read never
    /// records its digest (every read re-hashes), or a believed one is written
    /// over.
    #[test]
    fn a_wanted_digest_clear_of_its_window_is_recorded_and_no_other() {
        let cache = held_cache();
        let (path, named, later) = digested_authority(&cache, "config-digest-recorded");
        let stamp = stamp_of(&cache, &path).unwrap();
        let at = later.duration_since(std::time::UNIX_EPOCH).unwrap();
        record_digest(&cache, &named, (&stamp, at), &[9_u8; 32], false);
        assert_eq!(
            recorded_digest(&cache, &named, &stamp.fields),
            None,
            "not wanted"
        );
        record_digest(&cache, &named, (&stamp, at), &[7_u8; 32], true);
        assert_eq!(
            recorded_digest(&cache, &named, &stamp.fields),
            Some([7_u8; 32]),
            "wanted and clear of the window"
        );
    }

    /// A read within the file's racy window records no digest: a second change
    /// in the same tick would not show in the stamp beside it.
    #[test]
    fn an_authority_read_in_its_racy_window_records_no_digest() {
        let cache = held_cache();
        let (path, named, _) = digested_authority(&cache, "config-digest-racy");
        let changed = stamp_of(&cache, &path).unwrap().changed;
        read_at(&cache, &path, std::time::UNIX_EPOCH + changed);
        // ASKED OF THE STORE: an entry lives in the unit store, never at its
        // path, so `exists()` on the path held for any outcome.
        assert!(
            read_entry(
                &cache,
                &digest_path(&cache, &named).unwrap(),
                &digest_key(&named)
            )
            .is_none(),
            "no record in the window"
        );
    }

    /// A record is believed only under its own key: one carrying another
    /// name's key (or another format's) at this name's entry is refused, so a
    /// format bump or a misfiled record is a miss, never a digest lent.
    #[test]
    fn a_record_under_another_key_is_not_believed() {
        let cache = held_cache();
        let (path, named, _) = digested_authority(&cache, "config-digest-key");
        let fields = stamp_of(&cache, &path).unwrap().fields;
        let hex = blake3::Hash::from([7_u8; 32]).to_hex();
        write_entry(
            &cache,
            &digest_path(&cache, &named).unwrap(),
            &digest_key("/elsewhere/batten.toml"),
            format!("{fields}\n{hex}").as_bytes(),
        );
        assert_eq!(recorded_digest(&cache, &named, &fields), None);
        plant_digest(&cache, &named, &fields, &[7_u8; 32]);
        assert_eq!(
            recorded_digest(&cache, &named, &fields),
            Some([7_u8; 32]),
            "the premise: under its own key it is believed"
        );
    }

    /// A record beside the stamp taken BEFORE the read is not believed when the
    /// file moved across it: the bytes read may be newer than the stamp says.
    /// Nor is one written: the hash is of bytes the stamp does not describe.
    ///
    /// Fails by: a read the file moved across recording its digest beside the
    /// stamp from before it (bootstrap shard 7/8 at 34c6e4d1f survived `&&`
    /// as `||` in `text_digest`'s `wanted`).
    #[test]
    fn a_file_changed_across_its_read_is_hashed() {
        let cache = held_cache();
        let (path, named, later) = digested_authority(&cache, "config-digest-moving");
        let before = stamp_of(&cache, &path).unwrap();
        plant_digest(&cache, &named, &before.fields, &[7_u8; 32]);
        let text = "version = 1\n# moved\n";
        write_on(&cache, &path, text);
        let at = later.duration_since(std::time::UNIX_EPOCH).unwrap();
        assert_eq!(
            text_digest(&cache, &path, &named, (&before, at), text),
            *blake3::hash(text.as_bytes()).as_bytes()
        );
        assert_eq!(
            recorded_digest(&cache, &named, &before.fields),
            Some([7_u8; 32]),
            "a moved read writes no record"
        );
    }

    /// The digest is lent only to the allocation it was taken of AND the path it
    /// was read from: the same text keyed under another name is hashed.
    #[test]
    fn a_text_read_from_another_path_is_hashed() {
        let cache = held_cache();
        let (path, named, later) = digested_authority(&cache, "config-digest-path");
        let text = read_at(&cache, &path, later);
        assert!(held_digest(&cache, &text, &named).is_some(), "the premise");
        assert_eq!(held_digest(&cache, &text, "/elsewhere/batten.toml"), None);
    }

    #[test]
    fn an_unchanged_authority_is_read_once_and_the_same_text_is_shared() {
        let cache = held_cache();
        let path = Path::new(HELD_ROOT)
            .join("config-read-once")
            .join(CONFIG_FILE);
        write_on(&cache, &path, "version = 1\n");
        // Read at a fixed instant far past any write, clear of the racy window a
        // file just written is in, and never the clock: an assertion over a
        // value derived from `now` asserts on the clock (CLOUD-2991).
        let later = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1 << 33);
        let text = read_at(&cache, &path, later);
        assert!(
            std::sync::Arc::ptr_eq(&read_at(&cache, &path, later), &text),
            "a second read of an unchanged file is the same text"
        );
        assert!(
            !same_allocation(&text, "version = 1\n"),
            "equal bytes are not the allocation"
        );
        assert!(same_allocation(&text, &text));
        assert!(
            !same_allocation(&text, &text[..2]),
            "a prefix is not the allocation"
        );

        // A file just written is always racily clean, so the stamp is built.
        let secs = std::time::Duration::from_secs;
        let stamp = crate::cache::Stamp {
            fields: "identity".to_owned(),
            changed: secs(10),
        };
        assert!(unchanged_since("identity", secs(100), &stamp));
        assert!(
            !unchanged_since("other", secs(100), &stamp),
            "another identity"
        );
        assert!(
            !unchanged_since("identity", secs(10), &stamp),
            "racily clean"
        );
    }

    #[test]
    fn a_binary_is_behind_a_tree_whose_committed_schema_it_does_not_derive() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::files::Memory::new();
        let root = Path::new("/batten-memory-repo");
        let source = root.join(CONFIG_FILE);
        let source = source.to_str().unwrap();
        let behind = || binary_is_behind_the_config(&files, source, "version = 1\n");
        assert!(!behind(), "absent");
        let at = root.join(SCHEMA_PATH);
        files.create_dir_all(at.parent().unwrap()).unwrap();
        files
            .replace(&at, format!("{}\n", schema().unwrap()).as_bytes())
            .unwrap();
        assert!(!behind(), "the same schema");
        files.replace(&at, b"{}\n").unwrap();
        assert!(behind(), "another schema");
        assert!(
            !binary_is_behind_the_config(&crate::fsio::files::Disk, source, "version = 1\n"),
            "the disk holds no such tree, so not behind"
        );
    }

    const SCANNED: &str = "top = 1\n\
                           [[rule]]\n\
                           id = \"a\"\n\
                           list = [\n\
                           \x20 { k = \"v\" },\n\
                           ]\n\
                           # a comment = 1\n\
                           \n\
                           [[rule]]\n\
                           id = \"b\"\n\
                           [rule.nested]\n\
                           x = 1\n\
                           [plain]\n\
                           y = 2\n";

    fn at(needle: &str) -> usize {
        SCANNED.find(needle).expect("the fixture carries it")
    }

    fn second_row() -> usize {
        at("[[rule]]\nid = \"b\"")
    }

    #[test]
    fn a_key_extends_over_its_multi_line_value_to_the_next_structure() {
        assert_eq!(key_extent(SCANNED, at("list")), (at("list"), second_row()));
        assert_eq!(
            key_extent(SCANNED, at("id = \"a\"")),
            (at("id = \"a\""), at("list"))
        );
        assert_eq!(
            key_extent(SCANNED, at("y = 2")),
            (at("y = 2"), SCANNED.len())
        );
        assert_eq!(
            key_extent(SCANNED, at("x = 1")),
            (at("x = 1"), at("[plain]"))
        );
    }

    #[test]
    fn a_key_belongs_to_the_nearest_header_before_it() {
        let owner = |needle| owning_table(SCANNED, at(needle)).map(|(name, _)| name);
        assert_eq!(owner("top"), None);
        assert_eq!(owner("y = 2").as_deref(), Some("plain"));
        assert_eq!(owner("x = 1").as_deref(), Some("rule.nested"));
        assert_eq!(owner("list").as_deref(), Some("rule"));
    }

    #[test]
    fn a_span_inside_a_row_is_charged_to_that_row_and_none_else() {
        assert_eq!(
            owning_row(SCANNED, at("list")),
            Some(("rule".to_owned(), 0, at("[[rule]]")))
        );
        assert_eq!(
            owning_row(SCANNED, at("x = 1")),
            Some(("rule".to_owned(), 1, second_row()))
        );
        assert_eq!(
            owning_row(SCANNED, second_row()),
            Some(("rule".to_owned(), 1, second_row()))
        );
        assert_eq!(owning_row(SCANNED, at("y = 2")), None);
        assert_eq!(owning_row(SCANNED, at("top")), None);
        assert_eq!(row_end(SCANNED, at("[[rule]]"), "rule"), second_row());
        assert_eq!(row_end(SCANNED, second_row(), "rule"), at("[plain]"));
        assert_eq!(row_end(SCANNED, at("[plain]"), "plain"), SCANNED.len());
    }

    #[test]
    fn a_blank_keeps_every_newline_and_every_byte_offset() {
        let mut text = "ab\ncé\r\nd".to_owned();
        let len = text.len();
        blank(&mut text, 1, len - 1);
        assert_eq!(text, "a \n   \r\nd");
        assert_eq!(text.len(), len);
        assert_eq!(row_id("[[rule]]\nid = \"a\"\n").as_deref(), Some("a"));
        assert_eq!(row_id("[[rule]]\nx = 1\n"), None);
        assert_eq!(row_id("[[rule]]"), None);
    }

    #[test]
    fn a_drop_names_its_row_by_ordinal_or_none_for_a_key() {
        let row = |index| Unresolvable {
            section: "rule".to_owned(),
            unit: Unit::Row { id: None, index },
        };
        assert_eq!(row(0).row_index(), Some(0));
        assert_eq!(row(2).row_index(), Some(2));
        let key = Unresolvable {
            section: "capture".to_owned(),
            unit: Unit::Key("k".to_owned()),
        };
        assert_eq!(key.row_index(), None);
    }

    /// The source from [`crate::enter`]'s signature to the end of the file:
    /// the process prologue, then [`crate::run`] directly below it with its
    /// dispatch table (CLOUD-2840 moved the prologue ahead of the parse).
    ///
    /// Anchored on the signature rather than read whole, because the landmarks
    /// the ordering gate below reads are not unique in a file this size — a
    /// dispatch table is spelled `match command {` in a dozen helpers, and a gate
    /// that measured against the first one in the file would be measuring against
    /// whichever helper happened to sort earliest.
    fn run_body() -> &'static str {
        let entry = include_str!("lib.rs");
        let at = entry
            .find("pub fn enter(argv: &[std::ffi::OsString]")
            .expect("the library entry point is still spelled this way");
        let body = &entry[at..];
        let run_at = body
            .find("pub fn run(\n    cli: Cli,")
            .expect("`run` follows the entry");
        let table = body
            .find("\n    match command {")
            .expect("a dispatch table follows the entry");
        assert!(
            run_at < table,
            "`run` and its dispatch table follow the entry, so the table found is `run`'s"
        );
        body
    }

    /// The seam this gate holds: a verb that reads the forge without loading a
    /// policy has no declaration, so its request goes out anonymous and the
    /// refusal it earns is indistinguishable from a missing permission.
    ///
    /// Measured, not imagined — it is what `land lap`'s entry gates did, and the
    /// 403 they reported was read as an environment fault for most of a session.
    /// The repair is that the declaration is the RUN's — `run` reads the
    /// authority's `[forge]` row into the run's `rest::Fixture` (unless the
    /// caller handed one) — so the gate is over `run`'s prologue rather than
    /// over any one verb: the read must stand before the dispatch table, where
    /// no arm added later can route around it. Scanning the source is the only thing that can see "before" — a
    /// behavioural test can only observe the arm it happens to call, which is
    /// precisely the reasoning that let the hole open.
    #[test]
    fn the_forge_is_declared_before_the_dispatch_table_any_verb_enters() {
        let entry = run_body();
        let declaration = entry
            .find("config::declared_forge(")
            .expect("`run` reads the forge for this run");
        let dispatch = entry
            .find("\n    match command {")
            .expect("`run`'s dispatch table is still spelled the way this gate finds it");
        assert!(
            declaration < dispatch,
            "the forge declaration must stand before the dispatch table, or a verb \
             that loads no policy reads the forge with no credential named"
        );
    }

    /// Anti-vacuity for the gate above: both landmarks it reads are real, and a
    /// pass is a pass about an ordering rather than about two absences.
    #[test]
    fn the_declaration_gate_reads_two_landmarks_that_exist() {
        let entry = run_body();
        assert_eq!(
            entry.matches("config::declared_forge(").count(),
            1,
            "one writer, so the ordering the gate asserts is the only ordering"
        );
        assert!(
            entry.contains("\n    match command {"),
            "the dispatch table is the landmark the ordering is measured against"
        );
    }

    /// Tables whose entries are proven well formed at load, the call in
    /// [`parse_ungated`] that does it, and the class its refusal names.
    ///
    /// The third column is CLOUD-1313's, and it is what makes the census a gate
    /// over the refusal ABI rather than only over the call's existence: a
    /// validator whose call is still there but is no longer wrapped raises a
    /// classless `UsageError` again, which `batten policy explain` cannot
    /// resolve, and the test below fails naming the table.
    const VALIDATED_AT_LOAD: &[(&str, &str, Native)] = &[
        (
            "deferrals",
            "crate::deferral::validate(",
            Native::DeferralTableRefused,
        ),
        ("verbs", "crate::verbs::validate(", Native::VerbTableRefused),
        (
            "outcome",
            "crate::outcome::validate(",
            Native::OutcomeTableRefused,
        ),
        (
            "patterns",
            "crate::pattern::validate(",
            Native::PatternTableRefused,
        ),
        (
            "traversals",
            "crate::traversal::validate(",
            Native::TraversalTableRefused,
        ),
        (
            "registers",
            "crate::register::validate(",
            Native::RegisterTableRefused,
        ),
        (
            "verdicts",
            "crate::verdict::validate(",
            Native::VerdictTableRefused,
        ),
        (
            "redirects",
            "crate::config_check::redirect::validate(",
            Native::RedirectTableRefused,
        ),
        (
            "markers",
            "crate::config_check::markers::validate(",
            Native::MarkerTableRefused,
        ),
        // The LOCATED form (CLOUD-773): the loaders hold the config text, so a
        // composition refusal points at a line rather than only at a rule id.
        // `rules::validate_in` runs `rules::validate` first — one implementation,
        // an optional locator — so naming it here is naming the whole check.
        (
            "rules",
            "crate::config_check::rules::validate_in(",
            Native::RuleTableRefused,
        ),
        (
            "exec_patterns",
            "crate::config_check::outputs::validate(",
            Native::OutputTableRefused,
        ),
        // The second `OutputPattern` table, sharing the validator and the class
        // with the row above. Listed separately because the census is per FIELD:
        // two fields validated by one call site are two rows here, and collapsing
        // them would let one of the two go unwired unnoticed — which is CLOUD-242
        // and CLOUD-253's own shape, where both tables shipped together and the
        // fix wired up only one.
        (
            "verify_environment_patterns",
            "crate::config_check::outputs::validate_environment(",
            Native::VerifyEnvironmentTableRefused,
        ),
        (
            "provisions",
            "crate::config_check::provision::validate(",
            Native::ProvisionTableRefused,
        ),
        (
            "startup",
            "crate::config_check::startup::validate(",
            Native::StartupTableRefused,
        ),
        ("facts", "crate::facts::validate(", Native::FactTableRefused),
        (
            "mints",
            "crate::config_check::mint::validate(",
            Native::MintTableRefused,
        ),
        (
            "recorders",
            "crate::config_check::recorder::validate(",
            Native::RecorderTableRefused,
        ),
        (
            "records",
            "crate::config_check::record::validate(",
            Native::RecordTableRefused,
        ),
        (
            "steps",
            "crate::step_table::validate(",
            Native::StepTableRefused,
        ),
    ];

    /// The one CLASSED refusal that is not a `Config` table.
    ///
    /// `redirect::validate_remedies` needs a third table — the rule ids — so it
    /// is a call at the load rather than a validator over one field, and the
    /// census above (which scans `Vec<T>` fields) structurally cannot reach it.
    /// It is listed anyway because it is the refusal CLOUD-1189 owed a class to
    /// and could not declare one for, which is the case that produced
    /// CLOUD-1313: leaving it out would close the row without closing its cause.
    const CLASSED_BESIDE_THE_TABLES: &[(&str, Native)] = &[
        (
            "crate::config_check::redirect::validate_remedies(",
            Native::RemedyUnresolved,
        ),
        // Not a table: a census over every table's prose, run last (CLOUD-1642).
        ("meter_text(config)", Native::ProseColumnRefused),
        // Not a table: the retired dated tables, `[[waiver]]` among them,
        // refused wherever they are still spelled (CLOUD-2789).
        ("refuse_dated_tables(config)", Native::WaiverTableRefused),
    ];

    /// Tables proven well formed somewhere else, each with the reason. Listing
    /// an exemption is the point: a reader sees the justification rather than
    /// an absence, which is what an orphaned validator looks like.
    const VALIDATED_BY_ITS_RUNNER: &[(&str, &str)] = &[
        // CLOUD-2998: `land` loads the `[[stage]]` rows into a `Pipeline` and
        // `Pipeline::validate` refuses them (exit Usage) before any stage
        // spends, as it does the preset's shipped composition.
        ("stages", "Pipeline::validate"),
        // #1276: a `[[codemod]]` row names a recipe file, and `codemod run` and
        // `doctor`'s codemods check parse it (`codemod_recipe::parse`), which
        // refuses a malformed recipe before any file is rewritten.
        ("codemods", "codemod_recipe::parse"),
    ];

    #[test]
    fn every_typed_config_table_has_a_validation_call_site() {
        // The class behind CLOUD-242 and CLOUD-253: a validator whose only
        // caller is its own tests refuses nothing, while a doc comment, a PR
        // body and a passing test all say it does. Both tables shipped in one
        // commit; the first fix wired up one of them, and nothing here noticed
        // the other for a day. One reviewed list per destiny plus this
        // completeness check is the idiom `effect.rs` and `RuleKind::ALL`
        // already use — a new table must be classified or this fails.
        //
        // A `Vec<String>` field is a glob list with no typed entry to validate,
        // so it is exempt by its element type rather than by a third hand-kept
        // list that could itself go stale.
        //
        // A `#[serde(skip)]` field is exempt for the stronger reason that it is
        // not a config TABLE: no consumer can write it, because it is never
        // deserialized — the loader constructs it, and `unresolvable` is the
        // landed one. Classifying it under either list above would be a claim
        // about validating input that has no author, and that is the laundering
        // this check exists to refuse. It opens no hole either: a real table
        // marked `skip` cannot be written in a `batten.toml` at all, so its row
        // would already be dead by a route with its own gates.
        // `Config` moved to `config_model` (CLOUD-2789 phase 2); the loader's
        // validators stayed here, so each half reads its own file.
        let source = include_str!("config.rs");
        let model = include_str!("config_model.rs");
        let struct_body = {
            let start = model
                .find("pub struct Config {")
                .expect("Config is declared here");
            let rest = &model[start..];
            &rest[..rest.find("\n}").expect("the struct closes")]
        };
        // BOTH bodies, because the loader is two functions and the predicate is
        // about the loader. Reading only the first would report every section
        // the split moved as unwrapped — the false positive that gets a gate
        // switched off.
        let parse_body = [
            "fn validate_tables",
            "fn validate_module_vocabulary",
            "fn validate_sections",
            "fn validate_remedy_tables",
        ]
        .iter()
        .map(|name| {
            let start = source
                .find(name)
                .unwrap_or_else(|| panic!("`{name}` is declared here"));
            let rest = &source[start..];
            &rest[..rest.find("\n}").expect("the function closes")]
        })
        .collect::<Vec<_>>()
        .join("\n");
        let parse_body = parse_body.as_str();

        let mut seen = Vec::new();
        let mut not_deserialized = false;
        for line in struct_body.lines() {
            if line.trim().starts_with("#[serde(skip)]") {
                not_deserialized = true;
                continue;
            }
            // A field line at the struct's own indent, `pub` or private (the
            // fields went private behind accessors, CLOUD-2784).
            let Some(rest) = line
                .strip_prefix("    ")
                .filter(|rest| rest.starts_with(|c: char| c.is_ascii_lowercase()))
                .map(|rest| rest.strip_prefix("pub ").unwrap_or(rest))
            else {
                continue;
            };
            if std::mem::take(&mut not_deserialized) {
                continue;
            }
            // A table held as a [`Shared`] is still a table.
            let Some((field, element)) = rest
                .split_once(": Vec<")
                .or_else(|| rest.split_once(": Shared<"))
            else {
                continue;
            };
            if element.starts_with("String") {
                continue;
            }
            seen.push(field);

            let at_load = VALIDATED_AT_LOAD.iter().find(|(name, _, _)| *name == field);
            let by_runner = VALIDATED_BY_ITS_RUNNER
                .iter()
                .any(|(name, _)| *name == field);
            assert!(
                at_load.is_some() != by_runner,
                "config table `{field}` is in neither list (or both). Say where its entries \
                 are proven well formed: at load, or by the runner that evaluates them. A \
                 table nothing validates is a refusal that cannot fire (CLOUD-253)."
            );
            if let Some((_, call, _)) = at_load {
                assert!(
                    parse_body.contains(call),
                    "config table `{field}` is listed as validated at load, but \
                     `validate_tables` does not call `{call}`."
                );
            }
        }

        assert!(
            !seen.is_empty(),
            "the struct scan must actually find tables"
        );
        for name in VALIDATED_AT_LOAD
            .iter()
            .map(|(name, _, _)| name)
            .chain(VALIDATED_BY_ITS_RUNNER.iter().map(|(name, _)| name))
        {
            assert!(
                seen.contains(name),
                "`{name}` is listed but is no longer a Config table; drop the stale entry."
            );
        }
    }

    /// The refusal-ABI half of the census (CLOUD-1313).
    ///
    /// The test above proves the call is THERE. This one proves it is still
    /// *classed* — that its refusal names a declared class rather than the bare
    /// `String` that made a config fault the one refusal in this engine
    /// `batten policy explain` could not resolve.
    ///
    /// It reads the wrapping rather than trusting it, because a `?` that has
    /// lost its `under(..)` compiles, passes every other test, and silently
    /// returns to the pre-CLOUD-1313 shape.
    #[test]
    fn every_load_time_validator_refuses_under_a_declared_class() {
        let source = include_str!("config.rs");
        // BOTH bodies, because the loader is two functions and the predicate is
        // about the loader. Reading only the first would report every section
        // the split moved as unwrapped — the false positive that gets a gate
        // switched off.
        let parse_body = [
            "fn validate_tables",
            "fn validate_module_vocabulary",
            "fn validate_sections",
            "fn validate_remedy_tables",
        ]
        .iter()
        .map(|name| {
            let start = source
                .find(name)
                .unwrap_or_else(|| panic!("`{name}` is declared here"));
            let rest = &source[start..];
            &rest[..rest.find("\n}").expect("the function closes")]
        })
        .collect::<Vec<_>>()
        .join("\n");
        let parse_body = parse_body.as_str();

        let listed: Vec<(&str, &str, Native)> = VALIDATED_AT_LOAD
            .iter()
            .copied()
            .chain(
                CLASSED_BESIDE_THE_TABLES
                    .iter()
                    .map(|(call, native)| ("(not a Config table)", *call, *native)),
            )
            .collect();

        for (subject, call, native) in &listed {
            let at = parse_body
                .find(call)
                .unwrap_or_else(|| panic!("`{subject}`: `validate_tables` does not call `{call}`"));
            // The nearest `under(` before the call, and everything between it
            // and the call. Unwrapping the call makes that span reach back to
            // some *other* validator's wrapper, so the variant no longer
            // matches — which is the direction this has to fail in.
            let wrapper = parse_body[..at]
                .rfind("under(")
                .unwrap_or_else(|| panic!("`{subject}`: no `under(..)` precedes `{call}`"));
            let span = &parse_body[wrapper..at];
            let variant = format!("{native:?}");
            assert!(
                span.contains(&variant) && span.len() < 80,
                "`{subject}`: `{call}` is not wrapped in `under(Native::{variant}, ..)`, so its \
                 refusal carries no class and `batten policy explain {}` cannot reach it \
                 (CLOUD-1313).",
                native.id()
            );
        }

        // One table, one class. Two tables sharing a class would report the
        // wrong file to edit, and the span check above cannot see it.
        let mut classes: Vec<&str> = listed.iter().map(|(_, _, n)| n.id()).collect();
        classes.sort_unstable();
        let before = classes.len();
        classes.dedup();
        assert_eq!(
            before,
            classes.len(),
            "two load-time refusals share a class; each names the table a reader must edit"
        );

        // Both directions against the one authority. The forward direction
        // stops a class being declared for a loader that does not raise it; the
        // reverse stops a wrapped call whose class the published set — and so
        // the compiled-binary tier that reads it — has never heard of.
        let mut here: Vec<&str> = classes;
        let mut published: Vec<&str> = Native::CONFIG_FAULTS.iter().map(|n| n.id()).collect();
        published.sort_unstable();
        here.sort_unstable();
        assert_eq!(
            here, published,
            "`Native::CONFIG_FAULTS` and this census disagree about which classes the loader \
             raises; they are read by different tiers, so a disagreement means one of them is \
             describing a loader that does not exist"
        );
    }

    fn is_usage_error(err: &anyhow::Error) -> bool {
        err.downcast_ref::<UsageError>().is_some()
    }

    // --- config prose length (CLOUD-1642) ------------------------------------

    /// A value `len` characters long that starts with a sentinel no refusal may
    /// echo, so "pointer-only" is asserted rather than assumed.
    fn prose(len: usize) -> String {
        let mut value = "ZQXPROSE".to_owned();
        while value.len() < len {
            value.push('x');
        }
        value
    }

    /// The refusal `parse` raised, asserted to be the prose class and to carry
    /// none of the value.
    fn prose_refusal(err: &anyhow::Error) -> String {
        let usage = err
            .downcast_ref::<UsageError>()
            .unwrap_or_else(|| panic!("a usage error, got {err:#}"));
        assert_eq!(usage.verdict, Some(Native::ProseColumnRefused), "{err:#}");
        assert!(!usage.message.contains("ZQXPROSE"), "{}", usage.message);
        usage.message.clone()
    }

    /// A mutant flattening the tiers reddens here: one column per tier, at its cap
    /// and one over.
    #[test]
    fn a_column_one_over_its_tier_is_refused_by_pointer_and_at_its_cap_loads() {
        let startup = |len| {
            format!(
                "version = 1\n[[startup]]\nid = \"long\"\ncheck = [\"true\"]\ngloss = \"{}\"\n",
                prose(len)
            )
        };
        let redirect = |len| {
            format!(
                "version = 1\n[[redirect]]\nglob = \"*.frob\"\nmutation = \"{}\"\n",
                prose(len)
            )
        };
        let reason = |len| {
            format!(
                "version = 1\n[[rule]]\nid = \"r\"\nkind = \"shape\"\nscope = \"mediated_call\"\n\
                 pattern = \"x\"\nseverity = \"deny\"\nreason = \"{}\"\n",
                prose(len)
            )
        };
        for (config, cap, pointer) in [
            (
                &startup as &dyn Fn(usize) -> String,
                120,
                "startup[0].gloss",
            ),
            (&redirect, 512, "redirect[0].mutation"),
            (&reason, REMEDY_MAX, "rule[0].reason"),
        ] {
            parse(&ParseCache::off(), &config(cap), "test")
                .unwrap_or_else(|err| panic!("{pointer} at cap: {err:#}"));
            let err = parse(&ParseCache::off(), &config(cap + 1), "test").expect_err(pointer);
            let message = prose_refusal(&err);
            assert!(
                message.contains(&format!("{pointer} {} over {cap}", cap + 1)),
                "{message}"
            );
        }

        let mut seen = std::collections::BTreeSet::new();
        for column in TEXT_CENSUS {
            assert!(
                column.cap >= crate::verdict::GLOSS_MAX && column.cap <= TEXT_MAX,
                "{} is capped outside the tiers",
                column.path
            );
            assert!(seen.insert(column.path), "{} is listed twice", column.path);
        }
    }

    /// A mutant holding only census columns reddens here: a column the census does
    /// not name is still held to the ceiling.
    #[test]
    fn an_unlisted_string_column_is_held_to_the_text_ceiling() {
        let forbid = |len| {
            format!(
                "version = 1\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"{}\"\n\
                 pattern = \"x\"\nseverity = \"deny\"\n",
                prose(len)
            )
        };
        parse(&ParseCache::off(), &forbid(TEXT_MAX), "test")
            .expect("an unlisted column at the ceiling loads");
        let err = parse(&ParseCache::off(), &forbid(TEXT_MAX + 1), "test")
            .expect_err("one over the ceiling");
        let message = prose_refusal(&err);
        assert!(message.contains("rule[0].glob 1537 over 1536"), "{message}");
    }

    /// A mutant unwiring the override column reddens here.
    #[test]
    fn an_override_column_over_its_cap_is_refused_too() {
        let pattern = |len| {
            format!(
                "version = 1\n[[exec_pattern]]\nid = \"a\"\npattern = \"warning\"\n\
                 reason = \"{}\"\n",
                prose(len)
            )
        };
        parse_override(
            &crate::fsio::files::Memory::new(),
            &pattern(SENTENCE_MAX),
            "local",
        )
        .expect("an override reason at its cap loads");
        let err = parse_override(
            &crate::fsio::files::Memory::new(),
            &pattern(SENTENCE_MAX + 1),
            "local",
        )
        .expect_err("one over");
        let message = prose_refusal(&err);
        assert!(
            message.contains(&format!(
                "exec_pattern[0].reason {} over {SENTENCE_MAX}",
                SENTENCE_MAX + 1
            )),
            "{message}"
        );
    }

    /// A mutant metering the base reddens here: a config read from a
    /// ref is compared, never metered.
    #[test]
    fn an_over_cap_base_ref_is_compared_not_refused() {
        let text = format!(
            "version = 1\n[[startup]]\nid = \"long\"\ncheck = [\"true\"]\ngloss = \"{}\"\n",
            prose(121)
        );
        parse_base(&ParseCache::off(), &text, "origin/main:batten.toml")
            .expect("a base ref is compared, not metered");
        let err =
            parse(&ParseCache::off(), &text, "test").expect_err("the working tree is metered");
        prose_refusal(&err);
    }

    #[test]
    fn minimal_config_parses() {
        let config = parse(&ParseCache::off(), "version = 1\n", "test").unwrap();
        assert_eq!(*config.version_raw(), 1);
        assert_eq!(*config.min_batten_version_raw(), None);
    }

    #[test]
    fn optional_fields_round_trip() {
        let config = parse(
            &ParseCache::off(),
            "version = 1\nmin_batten_version = \"0.0.0\"\n",
            "test",
        )
        .unwrap();
        assert_eq!(config.min_batten_version_raw().as_deref(), Some("0.0.0"));
    }

    #[test]
    fn strictness_orders_weakest_first() {
        // The raise-only clamp is `candidate >= current` over this ordering, so
        // an accidental reordering of the variants would invert "tighten" into
        // "weaken" without any other test noticing.
        assert!(Strictness::Permissive < Strictness::Standard);
        assert!(Strictness::Standard < Strictness::Strict);
        assert_eq!(Strictness::default(), Strictness::Standard);
    }

    #[test]
    fn strictness_round_trips_through_toml() {
        let config = parse(
            &ParseCache::off(),
            "version = 1\nstrictness = \"strict\"\n",
            "test",
        )
        .unwrap();
        assert_eq!(*config.strictness_raw(), Some(Strictness::Strict));
    }

    #[test]
    fn unknown_strictness_value_is_a_usage_error() {
        let err = parse(
            &ParseCache::off(),
            "version = 1\nstrictness = \"whatever\"\n",
            "test",
        )
        .unwrap_err();
        assert!(is_usage_error(&err));
    }

    #[test]
    fn fail_on_warning_round_trips_through_toml() {
        // The config surface of the one promotion setting (CLOUD-49). Absent is
        // distinct from `false`: only the former lets a later layer claim the key.
        let config = parse(
            &ParseCache::off(),
            "version = 1\nfail_on_warning = true\n",
            "test",
        )
        .unwrap();
        assert_eq!(*config.fail_on_warning_raw(), Some(true));
        let off = parse(
            &ParseCache::off(),
            "version = 1\nfail_on_warning = false\n",
            "test",
        )
        .unwrap();
        assert_eq!(*off.fail_on_warning_raw(), Some(false));
        assert_eq!(
            *parse(&ParseCache::off(), "version = 1\n", "test")
                .unwrap()
                .fail_on_warning_raw(),
            None
        );
    }

    #[test]
    fn a_non_boolean_fail_on_warning_is_a_usage_error() {
        // The key's vocabulary is TOML's own boolean literals; a string that
        // merely looks like one is bad input, not a value to coerce. This is the
        // same typing discipline `version = "1"` is held to above.
        for value in ["\"true\"", "1", "\"yes\""] {
            let err = parse(
                &ParseCache::off(),
                &format!("version = 1\nfail_on_warning = {value}\n"),
                "test",
            )
            .unwrap_err();
            assert!(
                is_usage_error(&err),
                "fail_on_warning = {value} must be refused"
            );
        }
    }

    #[test]
    fn unknown_key_is_a_usage_error() {
        let err = parse(&ParseCache::off(), "version = 1\nbogus = true\n", "test").unwrap_err();
        assert!(is_usage_error(&err), "unknown key must be a usage error");
    }

    #[test]
    fn a_retired_key_is_tolerated_in_a_base_ref_and_refused_in_the_working_tree() {
        // The asymmetry IS the mechanism (CLOUD-780). A ref carries the config
        // the engine of its day accepted; the working tree is judged by this
        // one. Collapsing the two in either direction breaks something: refusing
        // the base makes retiring a key unlandable, and tolerating the working
        // tree makes a retired key silently inert in the file an author edits.
        let text = "version = 1\n[worktree]\npileup_threshold = 3\n";

        let base = parse_base(&ParseCache::off(), text, "origin/main:batten.toml")
            .expect("a base carrying a retired key is still comparable");
        assert_eq!(*base.version_raw(), SUPPORTED_VERSION);

        let err = parse(&ParseCache::off(), text, "batten.toml").unwrap_err();
        assert!(
            is_usage_error(&err),
            "the working tree gets no such tolerance"
        );
    }

    /// A base ref from before prose was bounded in tokens alone still compares:
    /// refusing it made every lint against such a trunk refuse to load.
    #[test]
    fn a_retired_budget_bound_is_tolerated_in_a_base_ref_and_refused_in_the_working_tree() {
        let text = "version = 1\n[budget.instructions]\nfiles = [\"AGENTS.md\"]\nmax_tokens = 10\nmax_lines = 199\n[budget.memories]\nfiles = [\"m.md\"]\nmax_tokens = 10\nmax_bytes_per_file = 40960\n";

        parse_base(&ParseCache::off(), text, "origin/main:batten.toml")
            .expect("a base carrying a retired budget bound is still comparable");

        let err = parse(&ParseCache::off(), text, "batten.toml").unwrap_err();
        assert!(
            is_usage_error(&err),
            "the working tree gets no such tolerance"
        );
    }

    #[test]
    fn a_base_ref_gets_no_tolerance_for_a_key_that_was_never_ours() {
        // The census is what keeps this from being blanket leniency: only the
        // keys `RETIRED_KEYS` names are dropped, so a typo in a base ref is the
        // usage error it has always been.
        let err = parse_base(
            &ParseCache::off(),
            "version = 1\nbogus = true\n",
            "origin/main:batten.toml",
        )
        .unwrap_err();
        assert!(is_usage_error(&err));
    }

    /// A table row for the window cases. The shipped `DEPRECATED_KEYS` is empty
    /// and should be — inventing a row so a test has something to find would put
    /// a key in the published schema no consumer should write — so the predicate
    /// takes its table as an argument and these supply one.
    fn window(expires: &'static str) -> Vec<Deprecation> {
        vec![Deprecation {
            key: "old_table",
            replacement: Some("new_table"),
            expires,
            issue: "CLOUD-360",
        }]
    }

    #[test]
    fn a_key_inside_its_window_parses_and_is_reported() {
        let table = window("2099-01-01");
        let (stripped, reported) = apply_window(
            "version = 1\n[old_table]\nvalue = 1\n",
            "batten.toml",
            &table,
            "2026-08-25",
        )
        .expect("an in-window key loads");
        assert_eq!(
            reported,
            vec![
                "old_table deprecated replacement=new_table expires=2099-01-01 (CLOUD-360)"
                    .to_owned()
            ],
            "the finding is pointer-only: key, replacement, expiry, owning row"
        );
        assert!(
            !reported.iter().any(|line| line.contains("value")),
            "a configured VALUE must never reach the diagnostic (rule 4)"
        );
        // And the stripped text is what the typed parse then accepts.
        parse(&ParseCache::off(), &stripped, "batten.toml").expect("the stripped config is valid");
    }

    #[test]
    fn a_key_past_its_expiry_is_refused_rather_than_reported() {
        let table = window("2026-01-01");
        let err = apply_window(
            "version = 1\n[old_table]\nvalue = 1\n",
            "batten.toml",
            &table,
            "2026-08-25",
        )
        .expect_err("an expired key is refused");
        assert!(
            is_usage_error(&err),
            "an expired key is exit 1, not a panic"
        );
        assert!(
            format!("{err}").contains("old_table expired"),
            "the refusal names the expired key: {err}"
        );
    }

    /// The boundary, stated rather than left to a reader: the window closes ON
    /// the expiry date, so `today == expires` is expired.
    #[test]
    fn the_window_closes_on_its_expiry_day_not_after_it() {
        let table = window("2026-08-25");
        assert!(
            matches!(
                deprecation_of(&table, "old_table", "2026-08-25"),
                Some(Standing::Expired { .. })
            ),
            "the expiry day is outside the window"
        );
        assert!(
            matches!(
                deprecation_of(&table, "old_table", "2026-08-24"),
                Some(Standing::Migrating { .. })
            ),
            "the day before it is inside"
        );
    }

    /// §7(c): the two refusals must stay TELLABLE APART. If a deprecated key and
    /// an unknown key produced the same diagnostic, the window would be
    /// invisible to the consumer it exists for.
    #[test]
    fn an_unknown_key_is_refused_differently_from_a_deprecated_one() {
        let table = window("2026-01-01");
        let expired = apply_window(
            "version = 1\n[old_table]\nvalue = 1\n",
            "batten.toml",
            &table,
            "2026-08-25",
        )
        .expect_err("expired");
        // A key the table never named is left for the typed parse, which refuses
        // it as unknown.
        let (passed, reported) = apply_window(
            "version = 1\n[never_ours]\nvalue = 1\n",
            "batten.toml",
            &table,
            "2026-08-25",
        )
        .expect("an unfamiliar key is not this predicate's to refuse");
        assert!(
            reported.is_empty(),
            "nothing to report about a key we never had"
        );
        let unknown = parse(&ParseCache::off(), &passed, "batten.toml")
            .expect_err("unknown keys stay errors");

        let (expired, unknown) = (format!("{expired}"), format!("{unknown}"));
        assert!(
            expired.contains("expired"),
            "the expired diagnostic says so: {expired}"
        );
        assert!(
            !unknown.contains("expired"),
            "an unknown key must not borrow the deprecation vocabulary: {unknown}"
        );
        assert_ne!(expired, unknown, "the two refusals are distinguishable");
    }

    /// The two tables are one authority read at two stages. A key in both is a
    /// contradiction: it cannot be simultaneously still-accepted and already-gone.
    #[test]
    fn a_key_leaving_the_schema_unannounced_is_a_finding() {
        let released = schema_keys(
            r#"{"properties":{"version":{},"gone":{},"kept":{}}}"#,
            "released",
        )
        .expect("the released schema reads");
        let current =
            schema_keys(r#"{"properties":{"version":{},"kept":{}}}"#, "current").expect("current");

        // Nothing announces it: a finding.
        assert_eq!(
            removals_unannounced(&released, &current, &[], &[]),
            vec!["gone".to_owned()],
            "an empty table makes every removal a finding, never none"
        );

        // Mid-window announces it.
        let window = window("2099-01-01");
        let mut mid = window.clone();
        mid[0] = Deprecation {
            key: "gone",
            replacement: Some("kept"),
            expires: "2099-01-01",
            issue: "CLOUD-360",
        };
        assert!(
            removals_unannounced(&released, &current, &mid, &[]).is_empty(),
            "a key inside its window is announced"
        );

        // And so does the contracted stage, because the two tables are one
        // authority read at consecutive points of a key's life.
        assert!(
            removals_unannounced(&released, &current, &[], &[("gone", "CLOUD-360")]).is_empty(),
            "a retired key was announced when its window ran"
        );
    }

    #[test]
    fn a_key_that_is_merely_added_is_not_a_removal() {
        let released = schema_keys(r#"{"properties":{"version":{}}}"#, "released").expect("rel");
        let current =
            schema_keys(r#"{"properties":{"version":{},"brand_new":{}}}"#, "current").expect("cur");
        assert!(
            removals_unannounced(&released, &current, &[], &[]).is_empty(),
            "the grammar governs removals; adding a key needs no window"
        );
    }

    /// A schema this cannot read is COULD NOT LOOK, never "declared no keys" —
    /// the latter would report every key as removed, or, read the other way
    /// round, would wave a real removal through (CLOUD-251).
    #[test]
    fn an_unreadable_schema_is_refused_rather_than_read_as_empty() {
        assert!(is_usage_error(
            &schema_keys("not json at all", "released").expect_err("refused")
        ));
        assert!(is_usage_error(
            &schema_keys(r#"{"title":"no properties here"}"#, "released").expect_err("refused")
        ));
    }

    #[test]
    fn no_key_is_both_deprecated_and_retired() {
        for row in DEPRECATED_KEYS {
            assert!(
                !RETIRED_KEYS.iter().any(|(key, _)| *key == row.key),
                "{} is in both tables; migrating and retired are consecutive \
                 stages, never concurrent ones",
                row.key
            );
        }
    }

    /// A malformed expiry would sort as some string and silently decide a window,
    /// so the shape is refused at the table rather than at the comparison.
    #[test]
    fn every_declared_expiry_is_a_date_and_names_its_row() {
        for row in DEPRECATED_KEYS {
            let parts: Vec<&str> = row.expires.split('-').collect();
            assert!(
                parts.len() == 3
                    && parts[0].len() == 4
                    && parts[1].len() == 2
                    && parts[2].len() == 2
                    && row.expires.chars().all(|c| c.is_ascii_digit() || c == '-'),
                "{}: expiry {:?} is not YYYY-MM-DD, so the lexical comparison that \
                 decides its window is not a chronological one",
                row.key,
                row.expires
            );
            assert!(
                row.issue.starts_with("CLOUD-"),
                "{}: a migration names the row that owns it",
                row.key
            );
        }
    }

    #[test]
    fn every_retired_key_names_the_issue_that_retired_it() {
        // A row nobody can date is a row nobody can drop, and dropping them once
        // no supported base carries the key is how this list stays short.
        for (key, why) in RETIRED_KEYS {
            assert!(!key.is_empty(), "a retired key needs a name");
            assert!(
                why.contains("CLOUD-"),
                "{key}: a retirement names the issue that decided it, got {why:?}"
            );
        }
    }

    #[test]
    fn unsupported_version_is_a_usage_error() {
        let err = parse(&ParseCache::off(), "version = 2\n", "test").unwrap_err();
        assert!(is_usage_error(&err));
        assert!(err.to_string().contains("unsupported config version 2"));
    }

    #[test]
    fn missing_version_is_a_usage_error() {
        let err = parse(
            &ParseCache::off(),
            "min_batten_version = \"0.0.0\"\n",
            "test",
        )
        .unwrap_err();
        assert!(is_usage_error(&err));
    }

    #[test]
    fn malformed_toml_is_a_usage_error() {
        // A syntactic parse failure is bad input (→ exit 1), not an internal error.
        let err = parse(&ParseCache::off(), "version = = 1\n", "test").unwrap_err();
        assert!(is_usage_error(&err), "malformed TOML must be a usage error");
    }

    #[test]
    fn wrong_value_type_is_a_usage_error() {
        // `version` is a u32; a string must be refused rather than coerced. This
        // pins the parser's typing behaviour — the surface a `toml` bump is most
        // likely to shift silently (see auto-bot-land.yml).
        let err = parse(&ParseCache::off(), "version = \"1\"\n", "test").unwrap_err();
        assert!(is_usage_error(&err), "type mismatch must be a usage error");
    }

    #[test]
    fn duplicate_key_is_a_usage_error() {
        // TOML forbids a key defined twice; ensure that stays a hard error and is
        // not last-wins-silently coerced by a future parser.
        let err = parse(&ParseCache::off(), "version = 1\nversion = 1\n", "test").unwrap_err();
        assert!(is_usage_error(&err), "duplicate key must be a usage error");
    }

    #[test]
    fn error_message_attributes_the_source() {
        // Parse errors must name their source so a consumer can locate the file.
        let err = parse(
            &ParseCache::off(),
            "version = = 1\n",
            "some/path/batten.toml",
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("some/path/batten.toml"),
            "parse error must attribute its source, got: {err}"
        );
    }

    // --- CLOUD-341: the seeded property, beside the loader it measures --------
    //
    // The four cases above pin the behaviours somebody thought of. A consumer's
    // `batten.toml` can use TOML constructs none of them exercises, so a parser
    // semantics shift there still escapes a green auto-land — the `toml` crate's
    // `+spec-1.1.0` line is the live example. This sweep is the half that does
    // not depend on having thought of the construct.
    //
    // **Deterministic and bounded, which is what licenses it on the landing
    // path.** The generator is a fixed xorshift over a fixed fragment pool, so
    // the corpus is a pure function of the seed range and a failure names a seed
    // a reader can re-run. The UNBOUNDED half is `fuzz/fuzz_targets/config_parse.rs`,
    // driven by libFuzzer on a schedule (`mise run fuzz`), and it shares this
    // property's body through `fuzz/properties.rs` rather than restating it.

    /// The seed range the sweep covers.
    ///
    /// A count rather than a duration: a wall-clock budget would make the corpus
    /// depend on how loaded the machine is, which is the non-determinism this
    /// tier exists not to have.
    const SEEDS: u64 = 512;

    /// A fixed xorshift64\*, so the corpus is a pure function of the seed.
    ///
    /// Hand-rolled rather than a generator crate: this needs a reproducible
    /// stream and nothing else, and a dependency whose algorithm may change
    /// between versions would make an old seed stop naming its own input.
    struct Seeded(u64);

    impl Seeded {
        fn new(seed: u64) -> Self {
            // Never zero: xorshift has a fixed point there and would emit one
            // document forever, which is a sweep that looks busy and is not.
            Seeded(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
        }

        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
            let index = usize::try_from(self.next() % from.len() as u64).unwrap_or(0);
            &from[index]
        }
    }

    /// TOML fragments, deliberately spanning constructs the hand-written cases
    /// never reach: dotted keys, inline tables, arrays of tables, literal and
    /// multi-line strings, integer spellings, datetimes, unicode keys, a BOM,
    /// CRLF, and outright junk.
    ///
    /// Mixed valid and invalid on purpose. A pool of only-valid fragments proves
    /// the accepting direction and says nothing about the refusing one, and a
    /// pool of only-invalid ones can never reach the round-trip clause at all.
    const FRAGMENTS: &[&str] = &[
        "version = 1\n",
        "version = 1_0\n",
        "version = 0x1\n",
        "version = +1\n",
        "version = \"1\"\n",
        "version = 1.0\n",
        "min_batten_version = \"0.0.1\"\n",
        "min_batten_version = '0.0.1'\n",
        "min_batten_version = \"\"\"0.0.1\"\"\"\n",
        "min_batten_version = 1979-05-27\n",
        "strictness = \"strict\"\n",
        "strictness = \"STRICT\"\n",
        "fail_on_warning = true\n",
        "fail_on_warning = \"true\"\n",
        "protected = [\"a/**\"]\n",
        "protected = [\"a/**\", ]\n",
        "protected = []\n",
        "protected = \"a/**\"\n",
        "scope = [\"!vendor/**\"]\n",
        "unlanded = [\"wip/**\"]\n",
        "[epoch]\ntracked = [\"batten.toml\"]\n",
        "epoch = { tracked = [\"batten.toml\"] }\n",
        "epoch.tracked = [\"batten.toml\"]\n",
        "[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"TODO\"\nseverity = \"deny\"\n",
        "[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\n",
        "[[rule]]\n",
        "must_land_on = \"origin/main\"\n",
        "# a comment that decides nothing\n",
        "\n",
        "\r\n",
        "\u{feff}",
        "\"ünïcode\" = 1\n",
        "not_a_key = true\n",
        "= 1\n",
        "version = = 1\n",
        "[unclosed\n",
        "\"\"\"\n",
    ];

    /// One seeded document.
    fn document(seed: u64) -> String {
        let mut rng = Seeded::new(seed);
        let lines = 1 + rng.next() % 6;
        let mut text = String::new();
        for _ in 0..lines {
            text.push_str(rng.pick(FRAGMENTS));
        }
        text
    }

    /// The round-trip clause, over one accepted config.
    ///
    /// Separated so the discriminator below can state that this — and only this
    /// — is what a silently-wrong value fails.
    fn round_trips(config: &Config) -> bool {
        let Ok(emitted) = emit(config) else {
            return false;
        };
        // `unresolvable` IS EXCLUDED, AND NOT AS A CONVENIENCE. It is a report
        // about the SOURCE TEXT rather than part of what the config decides: a
        // dropped row is absent from `emitted` by construction, so the reread
        // carries an empty list and always will. Comparing it would make every
        // pruned document fail this clause for a reason that is the prune
        // working. What must survive the round trip is the meaning, and the
        // drop is reported through `config show` rather than through equality
        // — `config_forward_compatible.rs` is the case that holds that.
        let mut want = config.clone();
        *want.unresolvable_mut() = Vec::new();
        parse(&ParseCache::off(), &emitted, "round-trip").is_ok_and(|reread| reread == want)
    }

    #[test]
    fn arbitrary_toml_reaches_one_of_exactly_two_outcomes() {
        // §2: a valid `Config`, or a usage error — never a panic (which would
        // abort this test rather than be caught, and that IS the assertion), and
        // never an internal error, which would be exit `3` for a malformed file
        // that is bad input rather than a broken engine.
        let mut accepted = 0_usize;
        let mut refused = 0_usize;
        for seed in 0..SEEDS {
            let text = document(seed);
            match parse(&ParseCache::off(), &text, "seeded") {
                Ok(config) => {
                    accepted += 1;
                    assert!(
                        round_trips(&config),
                        "seed {seed}: the loader accepted a value it does not read back"
                    );
                }
                Err(err) => {
                    refused += 1;
                    assert!(
                        is_usage_error(&err),
                        "seed {seed}: a rejected config is exit 1, never a policy verdict or an \
                         internal error"
                    );
                }
            }
        }
        // Both directions, or the sweep proves nothing: a corpus every input of
        // which is refused never reaches the round-trip clause, and one every
        // input of which is accepted never exercises the refusal.
        assert!(accepted > 0, "no seeded document was accepted");
        assert!(refused > 0, "no seeded document was refused");
    }

    #[test]
    fn the_seeded_sweep_is_deterministic_across_invocations() {
        // What licenses this on the landing path at all. A property that drew a
        // different corpus per run would fail on somebody else's machine for a
        // reason they cannot reproduce, which is the flake this tier is split to
        // avoid — the unbounded search is where nondeterminism is allowed, and
        // it gates nothing.
        let sweep = || -> Vec<(String, bool)> {
            (0..SEEDS)
                .map(|seed| {
                    let text = document(seed);
                    let verdict = parse(&ParseCache::off(), &text, "seeded").is_ok();
                    (text, verdict)
                })
                .collect()
        };
        assert_eq!(sweep(), sweep(), "the seeded corpus is not reproducible");
    }

    #[test]
    fn the_round_trip_clause_is_what_catches_a_silently_wrong_value() {
        // CLOUD-418, at its sharpest: the property IS the deliverable here, so
        // it has to be shown able to fail. This stands in for a mutated loader
        // that ACCEPTS a wrong value — the residual a flat auto-land cannot see,
        // and the one a `toml` bump is most likely to introduce by coercing a
        // value, dropping a table, or last-wins-merging a duplicate.
        let honest = parse(
            &ParseCache::off(),
            "version = 1\nstrictness = \"strict\"\n",
            "test",
        )
        .unwrap();
        assert!(round_trips(&honest), "an honest parse round-trips");

        // The same input read by a loader that quietly coerced one field. Note
        // what does NOT catch it: it is a valid `Config`, so the two-outcome
        // clause is satisfied, it never panics, and every other property in
        // `fuzz/properties.rs` — determinism, the clamp's totality, sortedness —
        // holds over it exactly as it does over the honest one.
        let mut coerced = honest.clone();
        *coerced.strictness_mut() = Some(Strictness::Permissive);
        assert!(
            parse(&ParseCache::off(), &emit(&coerced).unwrap(), "test").is_ok(),
            "the wrong value is still a valid config, which is what makes it silent"
        );
        assert_ne!(
            coerced, honest,
            "the mutation must be observable at all, or this case proves nothing"
        );

        // And what does catch it: reading the accepted value back and comparing.
        // `round_trips` is a fixed point of an honest loader, so the way to fail
        // it is for the value the loader reports to differ from the value its
        // own emitted bytes parse to.
        let reread = parse(&ParseCache::off(), &emit(&honest).unwrap(), "test").unwrap();
        assert_ne!(
            reread, coerced,
            "the round-trip comparison cannot distinguish the coerced value from the honest one"
        );
    }

    #[test]
    fn missing_file_is_a_usage_error() {
        // `load` keeps the strict reading. CLOUD-70 defaults the *authority*
        // loader, not this one: `doctor` reports a missing config as a finding
        // and `trust` compares an unreadable one against `declaring_nothing`,
        // and a `load` that answered with defaults would silently break both.
        let err = load(&ParseCache::off(), Path::new("does/not/exist/batten.toml")).unwrap_err();
        assert!(is_usage_error(&err));
    }

    #[test]
    fn a_missing_authority_loads_the_defaults() {
        // CLOUD-70's whole change, at the loader: absence selects layer 0.
        let (config, present) =
            load_authority(&ParseCache::off(), Path::new("does/not/exist/batten.toml")).unwrap();
        assert_eq!(present, Authority::Absent);
        assert_eq!(config, defaults());
        assert_eq!(*config.version_raw(), SUPPORTED_VERSION);
    }

    /// CLOUD-2095: the prologue's forge read costs no full config load, and
    /// still declares the forge. The authority carries a key no build knows, so
    /// a whole-file load would refuse it and declare nothing — the read must
    /// reach `[forge]` anyway.
    #[test]
    fn declaring_the_forge_parses_no_config() {
        let cache = held_cache();
        let dir = Path::new(HELD_ROOT).join("config-forge-alone");
        write_on(
            &cache,
            &dir.join(CONFIG_FILE),
            "version = 1\nkey_no_build_knows = true\n\n[forge]\ncredential_names = [\"BATTEN_FORGE_ALONE\"]\n",
        );
        let before = cache.parses();
        let declared = declared_forge(&cache, &dir);
        assert_eq!(
            cache.parses(),
            before,
            "the prologue's forge read must not load the whole authority"
        );
        assert_eq!(
            declared.map(|forge| forge.credential_names),
            Some(vec![String::from("BATTEN_FORGE_ALONE")]),
            "the forge is still declared"
        );
    }

    /// A CLONE IS THE SAME RUN (AU30): a parse through a clone counts into the
    /// run's own count and is remembered for the run, and the clone reads the
    /// environment the run states — what a blocking thread handed the run's
    /// cache needs, where the process default read the process's.
    #[test]
    fn a_clone_counts_into_its_runs_parses_and_reads_its_environment() {
        let cache = ParseCache::off().with_host_env(
            batten_ambient::host::HostEnv::default()
                .sealed()
                .set("BATTEN_CLONE_CASE", "stated"),
        );
        let clone = cache.clone();
        let text = "version = 1\n# a-clone-is-the-same-run\n";
        let before = cache.parses();
        parse_shared(&clone, text, "clone.toml").unwrap();
        assert_eq!(cache.parses(), before + 1, "the clone's parse is the run's");
        parse_shared(&cache, text, "clone.toml").unwrap();
        assert_eq!(cache.parses(), before + 1, "and the run remembers it");
        assert_eq!(
            clone.env().var("BATTEN_CLONE_CASE").as_deref(),
            Some("stated")
        );
    }

    /// A RUN'S LAP IS ITS OWN, AND ITS CLONES' (27 Dec, CLOUD-2904 AU30): a
    /// lap setting reads the lap the run carries — through a clone handed to
    /// a blocking thread too — and no other run's, whatever the process
    /// environment states; outside a lap the run's environment answers.
    ///
    /// Fails by: `lap_var` ignoring the run's lap, or a clone dropping it.
    #[test]
    fn a_runs_lap_is_its_own_and_its_clones() {
        let run_env = batten_ambient::host::HostEnv::default()
            .sealed()
            .set(crate::lap_env::ENTRY_GATES, "run-gates");
        let lap = |verify: &str| crate::lap_env::LapEnv {
            verify: Some(verify.to_owned()),
            ..crate::lap_env::LapEnv::default()
        };
        let first = ParseCache::off()
            .with_host_env(run_env.clone())
            .with_lap_env(lap("first"));
        let second = ParseCache::off()
            .with_host_env(run_env.clone())
            .with_lap_env(lap("second"));
        let outside = ParseCache::off().with_host_env(run_env);
        let process =
            batten_ambient::host::HostEnv::default().set(crate::lap_env::VERIFY, "process");
        batten_ambient::host::with_env(process, || {
            let verify = |cache: &ParseCache| cache.lap_var(crate::lap_env::VERIFY);
            assert_eq!(verify(&first).as_deref(), Some("first"));
            assert_eq!(verify(&first.clone()).as_deref(), Some("first"));
            assert_eq!(verify(&second).as_deref(), Some("second"));
            assert_eq!(verify(&outside), None, "outside a lap, never the process");
            assert_eq!(
                first.lap_var(crate::lap_env::ENTRY_GATES),
                None,
                "a setting the lap leaves unset is unset"
            );
            assert_eq!(
                outside.lap_var(crate::lap_env::ENTRY_GATES).as_deref(),
                Some("run-gates")
            );
        });
    }

    /// CLOUD-2103: the same bytes from the same source are parsed once per
    /// reader, and anything else — other bytes, another source — is parsed.
    /// The reader is the case's own value (AU26), so a parse beside it on
    /// another thread moves no count it reads.
    #[test]
    fn one_authority_is_parsed_once_per_process() {
        let cache = ParseCache::off();
        let text = "version = 1\n# one-authority-is-parsed-once\n";
        let first = parse_shared(&cache, text, "first.toml").unwrap();
        let before = cache.parses();
        let again = parse_shared(&cache, text, "first.toml").unwrap();
        assert_eq!(
            cache.parses(),
            before,
            "the same authority is not re-parsed"
        );
        assert_eq!(again, first, "and answers what the parse answered");
        parse_shared(&cache, text, "second.toml").unwrap();
        assert_eq!(cache.parses(), before + 1, "another source is parsed");
        parse_shared(&cache, "version = 1\n# other bytes\n", "second.toml").unwrap();
        assert_eq!(cache.parses(), before + 2, "other bytes are parsed");
        assert!(
            parse_shared(&cache, "version = 1\nnot toml at all [", "bad.toml").is_err(),
            "a refusal is still a refusal"
        );
    }

    /// CLOUD-2315: the parse cache may only serve a `Config` the encoding carries
    /// whole. Held over THIS repository's authority — every table and every
    /// `untagged`/`flatten` type it actually declares — because a field the
    /// encoding drops would otherwise be a gate silently missing from every hook
    /// call answered from the cache.
    /// A test's shared cache directory files the parse entry too (CLOUD-2904),
    /// so a validated authority is one process's parse and every other's
    /// decode. Fails by: the entry keyed under the process's own state root,
    /// which each case process has to itself.
    /// Two fixtures of one text with no schema beside them share a parse entry
    /// under a test's shared directory, and one with a schema beside it keeps
    /// its own (CLOUD-2904). Fails by: the entry keyed by the source's path,
    /// so every case's fixture is a miss.
    #[test]
    fn fixtures_of_one_text_share_a_parse_entry() {
        let files: std::sync::Arc<dyn crate::fsio::files::Files> =
            std::sync::Arc::new(crate::fsio::files::Memory::new());
        let cache = ParseCache::shared(&Path::new(HELD_ROOT).join("shared"))
            .with_files(std::sync::Arc::clone(&files));
        let unshared = ParseCache::off().with_files(std::sync::Arc::clone(&files));
        let one = Path::new(HELD_ROOT).join("config-parse-fixture-one");
        let two = Path::new(HELD_ROOT).join("config-parse-fixture-two");
        for dir in [&one, &two] {
            files.create_dir_all(dir).expect("a fixture's directory");
        }
        let a = one.join("batten.toml").to_string_lossy().into_owned();
        let b = two.join("batten.toml").to_string_lossy().into_owned();
        assert_eq!(parse_cache_path(&cache, &a), parse_cache_path(&cache, &b));
        assert_eq!(
            parse_cache_key(&cache, "version = 1\n", &a),
            parse_cache_key(&cache, "version = 1\n", &b)
        );
        assert_ne!(
            parse_cache_key(&unshared, "version = 1\n", &a),
            parse_cache_key(&unshared, "version = 1\n", &b),
            "a cache that shares no directory keys each fixture by its path"
        );
        write_on(&cache, &two.join(crate::config_model::SCHEMA_PATH), "{}");
        assert_ne!(
            parse_cache_path(&cache, &a),
            parse_cache_path(&cache, &b),
            "a source with a schema beside it keeps its own entry"
        );
    }

    #[test]
    fn a_shared_cache_directory_holds_the_parse_entry() {
        // A path, never made: where an entry is filed is computed, not looked up.
        let shared = Path::new(HELD_ROOT).join("config-parse-cache-shared");
        let entry =
            parse_cache_path(&ParseCache::shared(&shared), "batten.toml").expect("an entry path");
        assert!(
            entry.starts_with(shared.join("config")),
            "the entry is filed under the shared directory: {}",
            entry.display()
        );
    }

    #[test]
    fn one_config_survives_the_parse_cache_unchanged() {
        let text = super::committed_config_view();
        let cache = held_cache();
        let parsed = parse_ungated(&cache, &text, "batten.toml").unwrap();
        let entry = Path::new(HELD_ROOT).join("config").join("entry.cfg");
        let key = parse_cache_key(&cache, &text, "batten.toml");
        write_cached_parse(&cache, &entry, &key, &parsed);
        let served = read_cached_parse(&cache, &entry, &key).expect("a written entry is served");
        // THE ONE NAMED EXCEPTION: `[prune]`'s three keys retired by CLOUD-2198
        // are `skip_serializing` — read so an old config still loads, and read by
        // nothing after that — so the cache carries `None` where the parse kept
        // the ignored value. Cleared here BY NAME, so any other field the
        // encoding drops still fails this case.
        let mut expected = parsed.clone();
        if let Some(prune) = expected.prune_mut().as_mut() {
            prune.warm = None;
            prune.cold = None;
            prune.regrowable = None;
        }
        assert_eq!(
            served, expected,
            "the cache answers what the parse answered"
        );
        assert!(
            read_cached_parse(
                &cache,
                &entry,
                &parse_cache_key(&cache, &text, "other.toml")
            )
            .is_none(),
            "an entry written under another key is never served"
        );
    }

    /// Fails by: the authority read going to the disk whatever filesystem the
    /// run handed, so a case on the in-memory double reads the real tree — or
    /// believing a remembered text across an edit the filesystem's change
    /// identity records, so the edit is never seen (CLOUD-2904 AU31).
    #[test]
    fn the_authority_is_read_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let files = std::sync::Arc::new(crate::fsio::files::Memory::new());
        let root = Path::new("/batten-memory-repo");
        files.create_dir_all(root).expect("a directory in memory");
        let path = root.join("batten.toml");
        files
            .replace(&path, b"version = 1\n")
            .expect("a file in memory");
        let cache = ParseCache::off().with_files(files.clone());
        assert_eq!(
            read_text(&cache, &path).expect("read").as_str(),
            "version = 1\n"
        );
        files
            .replace(&path, b"version = 2\n")
            .expect("an edit in memory");
        assert_eq!(
            read_text(&cache, &path).expect("read").as_str(),
            "version = 2\n",
            "no change time to trust, so never a remembered answer"
        );
        assert!(
            read_text(&ParseCache::off(), &path).is_err(),
            "the disk holds no such tree"
        );
    }

    /// The pin's head and the authority's canonical name are read through the
    /// run's filesystem too (AU31), and the name's memo is the cache's own: a
    /// second cache in the same process asks its own filesystem (AU26).
    #[test]
    fn the_head_and_the_canonical_name_are_read_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let files = std::sync::Arc::new(crate::fsio::files::Memory::new());
        let root = Path::new("/batten-memory-head");
        files.create_dir_all(root).expect("a directory in memory");
        let path = root.join("batten.toml");
        files
            .replace(&path, b"version = 1\nengine = \"x\"\n[step]\nid = \"a\"\n")
            .expect("a file in memory");
        assert_eq!(
            read_head_in(files.as_ref(), &path).expect("a head"),
            "version = 1\nengine = \"x\"\n"
        );
        assert!(read_head(&path).is_err(), "the disk holds no such tree");
        let cache = ParseCache::off().with_files(files.clone());
        let spelled = path.to_string_lossy().into_owned();
        assert_eq!(
            canonical_source(&cache, &spelled),
            files
                .canonicalize(&path)
                .expect("memory canonicalizes")
                .to_string_lossy()
        );
        let other = ParseCache::off();
        assert_eq!(
            canonical_source(&other, "/batten-memory-head/absent.toml"),
            "/batten-memory-head/absent.toml",
            "the disk cannot resolve it, so the spelling stands; never the other cache's memo"
        );
    }

    /// CLOUD-2315: the remembered authority text answers a second read of the
    /// same file — by either spelling of its path — and never one after an edit,
    /// even an edit of the same length.
    #[test]
    fn an_authority_edited_between_two_reads_is_read_again() {
        let cache = held_cache();
        let dir = Path::new(HELD_ROOT).join("config-read-text");
        let path = dir.join(CONFIG_FILE);
        write_on(&cache, &path, "version = 1\n");
        let first = super::read_text(&cache, &path).expect("read");
        let again = super::read_text(&cache, &dir.join(".").join(CONFIG_FILE)).expect("read again");
        assert_eq!(first, again, "either spelling reads the same file");
        write_on(&cache, &path, "version = 2\n");
        assert_eq!(
            super::read_text(&cache, &path).expect("read").as_str(),
            "version = 2\n"
        );
    }

    /// CLOUD-2315: an edit to the authority is a miss, so a stale validated
    /// config can never answer for new bytes.
    #[test]
    fn an_edited_authority_is_not_answered_from_the_parse_cache() {
        assert_ne!(
            parse_cache_key(&ParseCache::off(), "version = 1\n", "batten.toml"),
            parse_cache_key(&ParseCache::off(), "version = 1\n# edited\n", "batten.toml"),
            "other bytes, another key"
        );
        assert_ne!(
            parse_cache_key(&ParseCache::off(), "version = 1\n", "batten.toml"),
            parse_cache_key(&ParseCache::off(), "version = 1\n", "other.toml"),
            "another source, another key"
        );
    }

    #[test]
    fn a_present_authority_is_parsed_and_reported_present() {
        let cache = held_cache();
        let path = Path::new(HELD_ROOT)
            .join("config-authority-present")
            .join(CONFIG_FILE);
        write_on(&cache, &path, "version = 1\nstrictness = \"strict\"\n");
        let (config, present) = load_authority_shared(&cache, &path).unwrap();
        assert_eq!(present, Authority::Present);
        assert_eq!(*config.strictness_raw(), Some(Strictness::Strict));
    }

    #[test]
    fn a_present_but_invalid_authority_is_still_a_usage_error() {
        // The asymmetry CLOUD-70 rests on: absence selects the defaults,
        // invalidity never does. Each of these three would be a *silent policy
        // downgrade* if it defaulted — the operator wrote a file, and answering
        // with the engine's own rules would report green over rules they wrote.
        let cache = held_cache();
        let path = Path::new(HELD_ROOT)
            .join("config-authority-invalid")
            .join(CONFIG_FILE);
        for text in [
            "version = = 1\n",          // malformed
            "version = 1\nbogus = 1\n", // unknown key
            "version = 2\n",            // unsupported version
                                        // `min_batten_version` above this build WAS the fourth entry here
                                        // and is deliberately gone (CLOUD-1572). CLOUD-70's asymmetry is
                                        // that absence selects the defaults and invalidity never does, and
                                        // the reason given is that defaulting would be a *silent policy
                                        // downgrade* — the operator wrote a file, and answering with the
                                        // engine's own rules would report green over rules they wrote.
                                        //
                                        // That reason does not reach a stale binary, because nothing
                                        // defaults: the operator's file loads as written, only rows this
                                        // build cannot read are dropped, and each one is named. What the
                                        // refusal bought instead was exit `1` — a Batten FAILURE rather than
                                        // a denial, so no failure path can block a call — which meant the
                                        // one state where batten KNOWS it is too old to be trusted was the
                                        // state in which it refused nothing at all.
                                        //
                                        // `config_forward_compatible.rs` carries the pair over the compiled
                                        // binary: below the floor the engine starts and says so, and with no
                                        // floor a bad variant is still refused.
        ] {
            write_on(&cache, &path, text);
            let err = load_authority_shared(&cache, &path).unwrap_err();
            assert!(
                is_usage_error(&err),
                "{text:?} must be refused, not defaulted"
            );
        }
    }

    #[test]
    fn the_defaults_declare_a_live_rule() {
        // An unconfigured `check` that evaluated nothing would exit 0 over every
        // repository on earth — the "did it even run" pass this engine exists to
        // refuse. The obligation is the same one `init::tests` puts on the
        // starter, over the other artifact a fresh consumer can arrive through.
        let config = defaults();
        assert!(
            !config.rules_raw().is_empty(),
            "the default layer ships no rule: a zero-config `check` would gate nothing"
        );
    }

    #[test]
    fn the_default_rules_pass_the_validator() {
        // Held to the validator every committed rule passes, so a hand-written
        // literal cannot ship a shape the loader would refuse from a file.
        crate::config_check::rules::validate(defaults().rules_raw())
            .expect("the default rules validate");
    }

    #[test]
    fn the_defaults_are_evaluable_by_the_read_only_surface() {
        // `check` refuses a spawning kind outright, so a default rule carrying
        // one would make the zero-config run exit 1 — the one exit CLOUD-70 says
        // a missing authority must never produce.
        for rule in defaults().rules_raw() {
            assert!(
                !rule.kind.carries_ambient_authority(),
                "default rule {} spawns, so `batten check` would refuse the whole run",
                rule.id
            );
            assert_eq!(
                rule.scope,
                crate::preset_catalog::RuleScope::Tree,
                "a default rule no tree scan evaluates would gate nothing"
            );
        }
    }

    #[test]
    fn the_defaults_leave_the_layer_zero_keys_unset() {
        // `strictness` and `fail_on_warning` have their layer-0 values in
        // `resolve`, and stating them again here would be a second defaults
        // table — two answers to one question, free to drift.
        let config = defaults();
        assert_eq!(*config.strictness_raw(), None);
        assert_eq!(*config.fail_on_warning_raw(), None);
    }

    #[test]
    fn the_defaults_carry_no_consumer_identifier() {
        // Non-negotiable rule 1, at the one place a compiled-in policy could
        // break it: every default rule must be meaningful in any repository, so
        // it names no path a particular project happens to have.
        for rule in defaults().rules_raw() {
            assert_eq!(rule.glob.as_deref(), Some("**/*"));
        }
    }

    #[test]
    fn the_defaults_note_names_the_config_file() {
        // The note spells the file name out because a `const` cannot format one;
        // this is what keeps the literal and `CONFIG_FILE` from drifting.
        assert!(DEFAULTS_NOTE.contains(CONFIG_FILE));
        assert!(
            !DEFAULTS_NOTE.contains('\n'),
            "the defaults note is exactly one line"
        );
    }

    #[test]
    fn the_committed_example_loads() {
        // The shipped batten.example.toml must actually load (DoD: it round-trips).
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../batten.example.toml");
        let config = load(&ParseCache::off(), &example).expect("batten.example.toml loads");
        assert_eq!(*config.version_raw(), SUPPORTED_VERSION);
    }

    #[test]
    fn the_shipped_starter_loads() {
        // The same obligation for the template `batten init` writes, which is the
        // artifact a consumer actually receives — the example above is a document
        // a reader copies by hand, and the two are gated separately until the
        // retirement lands (CLOUD-206's follow-up).
        let config = parse(&ParseCache::off(), crate::init::STARTER, CONFIG_FILE)
            .expect("the starter loads");
        assert_eq!(*config.version_raw(), SUPPORTED_VERSION);
    }

    /// A well-formed rule table with the given `severity` and `scope` lines
    /// spliced in, for the explicit-defaults and conflation cases below.
    fn rule_config(severity_line: &str, scope_line: &str) -> String {
        format!(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"**\"\n\
             pattern = \"x\"\n{severity_line}{scope_line}"
        )
    }

    #[test]
    fn a_rule_with_explicit_severity_and_scope_parses() {
        let config = parse(
            &ParseCache::off(),
            &rule_config("severity = \"warn\"\n", "scope = \"tree\"\n"),
            "test",
        )
        .unwrap();
        assert_eq!(config.rules_raw().len(), 1);
        assert_eq!(
            config.rules_raw()[0].severity(),
            crate::severity::RuleSeverity::Advise
        );
        assert_eq!(
            config.rules_raw()[0].scope,
            crate::preset_catalog::RuleScope::Tree
        );
    }

    #[test]
    fn a_rule_omitting_severity_is_a_usage_error() {
        // The explicit-defaults discipline (CLOUD-61): a committed rule states
        // its severity or the file does not parse. No implicit fallback exists
        // for the parser to fall into.
        let err = parse(
            &ParseCache::off(),
            &rule_config("", "scope = \"tree\"\n"),
            "test",
        )
        .unwrap_err();
        assert!(is_usage_error(&err));
        assert!(
            err.to_string().contains("severity"),
            "the refusal must name the missing key, got: {err}"
        );
    }

    #[test]
    fn a_severity_token_in_the_scope_key_is_a_usage_error() {
        // Scope ≠ severity: the two keys' vocabularies never cross, so writing
        // one axis's value into the other key is bad input, not a lenient read.
        for token in ["deny", "warn", "allow"] {
            let err = parse(
                &ParseCache::off(),
                &rule_config("severity = \"deny\"\n", &format!("scope = \"{token}\"\n")),
                "test",
            )
            .unwrap_err();
            assert!(is_usage_error(&err), "scope = \"{token}\" must be refused");
        }
    }

    /// A TYPO STILL COSTS THE FILE, and the schema comparison is why that
    /// survived the forward-compatibility fix.
    ///
    /// `tree` is a `scope`, never a `severity`, and this fixture ships no
    /// `schema/batten.schema.json` — so `binary_is_behind_the_committed_schema`
    /// reads could-not-look, returns `false`, and the lenient arm is never
    /// reached. That is the direction a miss must take: only a MEASURED
    /// disagreement between this build's derived schema and the committed one
    /// buys a dropped row.
    #[test]
    fn a_scope_token_in_the_severity_key_is_a_usage_error() {
        let err = parse(
            &ParseCache::off(),
            &rule_config("severity = \"tree\"\n", ""),
            "test",
        )
        .unwrap_err();
        assert!(is_usage_error(&err), "severity = \"tree\" must be refused");
    }

    #[test]
    fn an_unknown_key_is_told_apart_from_a_value_this_build_refuses() {
        // THE PAIR IS THE POINT, because each half alone is satisfied by a
        // build that gets the other half wrong. The unknown key must cost its
        // row; the bad variant must cost the file. Same section, same row
        // shape, one line different.
        //
        // This is also the guard on `is_unknown_key` reading serde's message: a
        // reworded `unknown_field` makes the first half refuse rather than
        // drop, which is CLOUD-1428's fail-open returning, and this reddens
        // instead of it returning silently.
        let dropped = parse(
            &ParseCache::off(),
            &format!(
                "{}from_a_newer_schema = true\n",
                rule_config("severity = \"deny\"\n", "scope = \"tree\"\n")
            ),
            "test",
        )
        .expect("an unknown key costs its own row, never the file");
        assert!(
            dropped.rules_raw().is_empty(),
            "the row this build cannot resolve must not be enforced"
        );
        assert_eq!(
            dropped.unresolvable_raw().len(),
            1,
            "and it must be reported rather than silently discarded"
        );
        assert_eq!(dropped.unresolvable_raw()[0].line(), "rule r");

        let refused = parse(
            &ParseCache::off(),
            &rule_config("severity = \"nonesuch\"\n", ""),
            "test",
        )
        .unwrap_err();
        assert!(
            is_usage_error(&refused),
            "a value whose KEY this build knows is bad input, never a lenient drop"
        );
    }

    /// Code review of CLOUD-2315: `unresolvable` is `#[serde(skip)]`, so a parse
    /// that dropped a row is never stored — served back, it would carry no
    /// dropped rows and the "enforces nothing" report would go silent.
    #[test]
    fn an_authority_with_a_dropped_row_is_never_stored_in_the_parse_cache() {
        let cache = held_cache();
        let dir = Path::new(HELD_ROOT).join("config-dropped-row-uncached");
        let text = format!(
            "{}from_a_newer_schema = true\n",
            rule_config("severity = \"deny\"\n", "scope = \"tree\"\n")
        );
        let source = dir.join(CONFIG_FILE).to_string_lossy().into_owned();
        let parsed = parse_remembered_with(&cache, &text, &source, true)
            .expect("an unknown key costs its row");
        assert_eq!(
            parsed.unresolvable_raw().len(),
            1,
            "the fixture drops its row"
        );
        let entry = parse_cache_path(&cache, &source).expect("a cache path");
        assert!(
            read_entry(&cache, &entry, &parse_cache_key(&cache, &text, &source)).is_none(),
            "a parse that dropped a row must not be served from the cache"
        );
    }
}

/// The fields of a `[[step]]` row that only schedule it, in no part of the
/// config a step key reads (CLOUD-2960).
pub(crate) const STEP_SCHEDULING: [&str; 4] = ["journal", "group", "depends_on", "run"];

/// The config `text` with what no step key reads removed IN PLACE:
/// the `engine` pin, each `[[step]]` row's scheduling fields, and a row that
/// declares nothing else. The view a case reads the config through, so it reads
/// what the key does (CLOUD-2960). Edited rather than re-serialized, so every
/// table keeps its layout: a case that reads the file section by section finds
/// each section where the file wrote it, nested inline tables included.
#[must_use]
pub fn config_view(text: &str) -> Option<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().ok()?;
    doc.remove("engine");
    if let Some(rows) = doc
        .get_mut("step")
        .and_then(toml_edit::Item::as_array_of_tables_mut)
    {
        for row in rows.iter_mut() {
            for field in STEP_SCHEDULING {
                row.remove(field);
            }
        }
        rows.retain(|row| row.iter().any(|(key, _)| key != "id"));
        if rows.is_empty() {
            doc.remove("step");
        }
    }
    Some(doc.to_string())
}

/// The config `text` with only the top-level `engine` pin removed, in place
/// (CLOUD-2784): the `step config --raw` view, scheduling fields kept, so a pin
/// bump moves no raw row and a gate row's `group` edit moves every one.
#[must_use]
pub fn config_raw(text: &str) -> Option<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().ok()?;
    doc.remove("engine");
    Some(doc.to_string())
}

/// This repository's committed config as a step key sees it (CLOUD-2960), for
/// the crate's own unit tests: the twin of the integration suite's
/// `common::committed_config`, so no case reads bytes its step does not key.
#[cfg(test)]
#[must_use]
pub(crate) fn committed_config_view() -> String {
    // THE ONE READ OF THE CHECKOUT CONFIG in the crate's sources (CLOUD-2960).
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../batten.toml");
    let text = crate::fsio::stream::source_text(path).unwrap_or_default();
    config_view(&text).unwrap_or_default()
}

/// THE VIEW LOADS (CLOUD-2960): every case reading the committed config reads
/// it through [`committed_config_view`], so a view the engine cannot load fails
/// every one of them for a reason that is not theirs.
///
/// Fails by: the view's TOML losing or misplacing a value the loader requires.
#[cfg(test)]
#[test]
fn the_view_of_the_committed_config_loads() {
    let view = committed_config_view();
    assert!(!view.is_empty(), "the committed config has a view");
    if let Err(why) = parse_ungated(&ParseCache::off(), &view, "view") {
        panic!("the view does not load: {why:#}");
    }
}
