//! `batten wiring` — the one write path over a host's hook registrations.
//!
//! [`crate::doctor`] answers *is there a hook here that is not mine*. This module
//! is the half that can do something about it, and it is a separate module for
//! the reason `doctor`'s own header gives: that verb promises never to return a
//! policy verdict and never to act, and a destructive write inside it would make
//! both promises conditional on which subcommand you typed.
//!
//! # Record, then repair — and never the other way round
//!
//! A harness reads its hook wiring once, when a session starts. So a repair
//! performed mid-session changes what is on DISK and cannot change what the
//! running host has already loaded, and a census taken after the repair reports
//! `merged_siblings: 0` over a runtime still dispatching the siblings it just
//! deleted. That is a manufactured false green, and strictly worse than the
//! expiring waiver table this capability replaced: a waiver at least says which
//! reductions it excuses.
//!
//! So [`reclaim`] writes the AT-LOAD record before it edits a byte, and the
//! consumer's gate reads that record rather than the disk. Two numbers
//! disagreeing is the honest answer — *this session is running wiring that no
//! longer exists; restart to pick up the repair* — and one number agreeing at
//! zero is the honest green.
//!
//! # Why the record is not session-keyed, and what clears it
//!
//! There is no portable session identity to key on, and a timestamp would only
//! move the question. What there IS, exactly once per session, is the moment the
//! host re-reads its wiring: [`crate::config_model::Event::SessionStart`]. At that
//! instant live and at-load are the same by definition, so the record is
//! **cleared** there ([`clear_at_load`]) and written only by [`reclaim`].
//!
//! **Which is why reclaim is not run from a session-start handler.** The plan
//! this implements wanted the merged arm repaired automatically on
//! `SessionStart`. It cannot be: the clear and the record would then both happen
//! inside one unordered batch of handlers, and whichever landed second would
//! decide — a coin toss between the honest red and exactly the false green the
//! record exists to prevent. An unorderable pair is not a race to tune, so the
//! verb stays explicitly invoked and the clear keeps its one writer.
//!
//! # Scope: the merged surfaces, never the committed one
//!
//! [`reclaim`] edits only files under the caller's home directory. A committed
//! surface is version-controlled, reviewed, and the subject of `doctor hooks`'s
//! own findings; rewriting it from here would fight `tree-clean` on every run.
//! The `same_file` arm is what enforces that, and it is a correctness property
//! rather than an optimisation: several hosts spell their user-level surface and
//! their project-level one identically, so a checkout sitting AT the home
//! directory resolves both to one file.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use crate::hook::HarnessExt as _;
use crate::hook::HarnessWiringExt as _;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::{git, hook};
// The section's declaration lives with the model (CLOUD-2789).
use crate::config_model::Disarm;

/// The event map inside a wiring file.
///
/// One expression for both shapes of [`hook::WiringFile`], read from the
/// harness's own declaration rather than from a `(.hooks // .)` guess. The bash
/// gate carried that guess as a second copy of the Key/Whole split; deleting the
/// copy is the point of moving this in-process, not a side effect.
///
/// Lives here rather than in [`crate::doctor`] so that the reader and the writer
/// cannot disagree about what a registration IS. `merged_under`'s own comment
/// asks for exactly that — "a sibling count that disagreed with the committed one
/// about what a sibling is could not be summed with it" — and a second copy in
/// the write path would be the same defect one layer over.
pub(crate) fn committed_events(
    document: &batten_facts::json::Value,
    file: hook::WiringFile,
) -> Option<Cow<'_, batten_facts::json::Map<String, batten_facts::json::Value>>> {
    let key = event_key(file);
    // AN ABSENT KEY IS AN EMPTY MAP, NEVER UNREADABLE, and the distinction is a
    // verdict rather than a detail. A settings file carrying `permissions` and no
    // `hooks` parses perfectly and registers batten nowhere — which under
    // "registered on every surface" is the MAXIMAL disagreement, one
    // `event-unregistered` per event. Reading it as "could not look" would answer
    // a question nobody asked and hide the one that was.
    //
    // What is genuinely unreadable is a document that is not an object, or a
    // `hooks` that is not one.
    match document.get(key) {
        None => document
            .is_object()
            .then(|| Cow::Owned(batten_facts::json::Map::new())),
        Some(value) => value.as_object().map(Cow::Borrowed),
    }
}

/// Which key a wiring file's events live under.
///
/// Extracted so the mutable walk in [`prune_siblings`] and the immutable read in
/// [`committed_events`] cannot pick different keys — the one way those two could
/// silently stop describing the same document.
const fn event_key(file: hook::WiringFile) -> &'static str {
    match file {
        hook::WiringFile::Key { key, .. } => key,
        // A hooks-only file is what `render_wiring` emits whole, and what it
        // emits is `{"hooks": {…}}`.
        hook::WiringFile::Whole(_) => "hooks",
    }
}

/// Every `{matcher, command}` pair registered under one event, read in the
/// entry shape the host reads (CLOUD-2694).
///
/// One shape per host, never both: a nested entry on a flat host is a hook that
/// can never fire, so counting it would report it installed.
pub(crate) fn entries_under(
    value: &batten_facts::json::Value,
    shape: hook::EntryShape,
) -> Vec<(Option<&str>, &str)> {
    let mut pairs = Vec::new();
    for entry in value.as_array().into_iter().flatten() {
        let matcher = entry
            .get("matcher")
            .and_then(batten_facts::json::Value::as_str);
        for command in entry_commands(entry, shape) {
            pairs.push((matcher, command));
        }
    }
    pairs
}

/// The commands one entry registers, in `shape`.
fn entry_commands(entry: &batten_facts::json::Value, shape: hook::EntryShape) -> Vec<&str> {
    match shape {
        hook::EntryShape::Flat { read, .. } => flat_command(entry, read).into_iter().collect(),
        hook::EntryShape::Nested => nested_commands(entry),
    }
}

/// A flat entry's command: the first of `read` it carries as a string.
fn flat_command<'a>(entry: &'a batten_facts::json::Value, read: &[&str]) -> Option<&'a str> {
    read.iter()
        .find_map(|key| entry.get(*key).and_then(batten_facts::json::Value::as_str))
}

/// A nested entry's commands: `hooks[].command`.
fn nested_commands(entry: &batten_facts::json::Value) -> Vec<&str> {
    entry
        .get("hooks")
        .and_then(batten_facts::json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|hook| {
            hook.get("command")
                .and_then(batten_facts::json::Value::as_str)
        })
        .collect()
}

/// One new entry carrying `command`, in `shape` (CLOUD-2694), bounded where
/// [`hook::entry_timeout`] says the host's event is (CLOUD-2840).
fn new_entry(
    harness: crate::config_model::Harness,
    shape: hook::EntryShape,
    spelling: &str,
    command: &str,
) -> batten_facts::json::Value {
    match shape {
        hook::EntryShape::Flat { write, .. } => {
            let mut entry = batten_facts::json::Map::new();
            entry.insert(
                "type".to_owned(),
                batten_facts::json::Value::from("command"),
            );
            entry.insert(write.to_owned(), batten_facts::json::Value::from(command));
            batten_facts::json::Value::Object(entry)
        }
        hook::EntryShape::Nested => match hook::entry_timeout(harness, spelling) {
            Some(seconds) => batten_facts::json::json!({
                "hooks": [{"type": "command", "command": command, "timeout": seconds}]
            }),
            None => batten_facts::json::json!({"hooks": [{"type": "command", "command": command}]}),
        },
    }
}

// `same_file` and `same_bytes` live in `crate::fsio`, the leaf every caller can
// reach without pulling `wiring` (and through it `doctor`) into the crate's
// cycle: `provision` and `install` read them too.
use crate::fsio::same_file;

/// Whether one registered command is batten's own.
///
/// **The same selector both sides of the census use**, and deliberately broader
/// than "does this reach the engine": asking the narrow question would make a
/// renamed command *invisible* rather than *wrong*, so a mis-registered batten
/// would be reclaimed as somebody else's hook. Selected broadly, judged
/// narrowly, which is `diagnose_harness`'s rule and has to be this path's too.
fn is_batten(entry: &str, command: &str) -> bool {
    entry.contains(command) || entry.contains("batten")
}

/// One `(harness, event)` pair and how many non-batten registrations it carried.
///
/// **Pointer-only, and the omission is the point** (non-negotiable rule 4): no
/// path, no `$HOME`, and not even the offending command's basename. A basename is
/// a filename off somebody's disk, and the gate that consumes this needs only to
/// know that the count was non-zero — so carrying one would buy a nicer message
/// with a leak. Which command it was is answerable from the file the harness and
/// event name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct AtLoadRow {
    /// The harness whose merged surface carried them.
    pub harness: String,
    /// The event they were registered on, in the host's own spelling.
    pub event: String,
    /// How many of them were not batten's.
    pub siblings: usize,
}

/// What this session's harnesses had loaded before any repair.
///
/// Byte-stable under `-J` for §6's reason: the rows come back in
/// [`crate::config_model::Harness::ALL`] order and, within a harness, in the order the host's
/// own document lists its events, so two runs over one disk state serialise
/// identically.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct AtLoad {
    /// One row per `(harness, event)` that carried a non-batten registration.
    pub rows: Vec<AtLoadRow>,
}

impl AtLoad {
    /// Every non-batten registration the record accounts for.
    #[must_use]
    pub fn siblings(&self) -> usize {
        self.rows.iter().map(|row| row.siblings).sum()
    }
}

/// Where the at-load record lives.
///
/// Under `$GIT_DIR`, beside `batten-receipts`, for the three reasons that store
/// picked it: never committed, per-worktree rather than per-checkout, and gone
/// when the container is reclaimed — which is correct here, because a record of
/// what a dead session had loaded is worth nothing to a live one.
fn record_path(git_dir: &Path) -> PathBuf {
    git_dir.join("batten-wiring").join("at-load.json")
}

/// Read the at-load record, or `None` when no repair has been recorded.
///
/// **A record that will not parse reads as absent**, not as an error. The
/// consumer's gate falls back to the live disk when there is no record, and a
/// live read is a strictly better answer than a refusal it cannot act on — the
/// same fail-open direction `diagnose_hooks` takes on an unreadable config.
///
/// # Errors
///
/// Returns an error only when `dir` is not a git repository, since then there is
/// no store to have looked in.
pub fn read_at_load(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
) -> Result<Option<AtLoad>> {
    let path = record_path(&crate::git::store_git_dir(host_env, dir)?);
    let Ok(raw) = files.source_text(&path) else {
        return Ok(None);
    };
    Ok(batten_facts::json::from_str(&raw).ok())
}

/// Drop the at-load record, and say whether there was one.
///
/// Called from the `SessionStart` path of [`crate::run_hook`], which is the one
/// moment a host's loaded wiring and its on-disk wiring are the same by
/// definition. Failure to remove is swallowed by the caller rather than reported:
/// a session-start handler that refused a session over a stale bookkeeping file
/// would be a gate on the wrong object.
///
/// # Errors
///
/// Returns an error when `dir` is not a git repository, or when a record exists
/// and cannot be removed.
pub fn clear_at_load(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
) -> Result<bool> {
    let path = record_path(&crate::git::store_git_dir(host_env, dir)?);
    // ONE OPERATION, the check and the act: `NotFound` is "there was none".
    match files.remove_file(&path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// What one [`reclaim`] did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct Reclaimed {
    /// The non-batten registrations found, per `(harness, event)`.
    pub rows: Vec<AtLoadRow>,
    /// How many merged surfaces were read and judged.
    pub surfaces_read: usize,
    /// How many were rewritten. Zero under a dry run, and zero when nothing was
    /// found — which the row list is what distinguishes.
    pub surfaces_written: usize,
    /// Whether the at-load record was written by this call. `false` when one
    /// already existed, because the FIRST record is the one that describes what
    /// the running session loaded and a second would describe the repair.
    pub recorded: bool,
    /// Whether this environment declared itself disposable, so the repair was
    /// allowed to write (CLOUD-1383).
    ///
    /// Carried on the result rather than inferred from `surfaces_written == 0`,
    /// because those are different answers with different remedies: a
    /// conservative run that found nothing and a conservative run that found two
    /// siblings it may not touch both write nothing, and only the second has
    /// something for a reader to do.
    pub authoritative: bool,
}

impl Reclaimed {
    /// Every non-batten registration this call found.
    #[must_use]
    pub fn siblings(&self) -> usize {
        self.rows.iter().map(|row| row.siblings).sum()
    }
}

/// Remove every non-batten hook registration from this host's merged surfaces.
///
/// The inverse of `doctor`'s merged census, over the same surfaces and with the
/// same selector. Ranged over [`crate::config_model::Harness::ALL`] rather than a table, so a
/// seventh adapter is reclaimed the day it lands instead of silently skipped.
///
/// **The at-load record is written before the first byte changes**, and only when
/// none exists. The assertion is `tests/wiring-reclaim.bats`'s `RECORD BEFORE
/// REPAIR: the record carries the pre-repair count`, plus `the record is written
/// ONCE, so a second run cannot report the repair` for the only-when-none-exists
/// half — over the compiled binary and a real `$HOME` on disk, which is the tier
/// that can see this at all. A unit case here would build the document the engine
/// may be unable to locate, which is the shape `rules/policy-modules.md`
/// names. An earlier draft of this comment cited a Rust test name that was never
/// written; caught in review of #714.
///
/// # Errors
///
/// Returns an error when `dir` is not a git repository, when the record cannot be
/// written, or when a surface that parsed cannot be written back. A surface that
/// could not be READ is not an error — it is a could-not-look, counted out of
/// `surfaces_read` and left alone, because a file this verb cannot parse is one
/// it must not rewrite.
///
/// The filesystem and environment are the run's (CLOUD-2904 AU30).
pub fn reclaim(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    home: &Path,
    dry_run: bool,
    env: &hook::EnvRead<'_>,
) -> Result<Reclaimed> {
    // WHOSE `$HOME` IS THIS (CLOUD-1383). The census below is right about WHAT is
    // a sibling on either kind of machine; what it cannot know is whether removing
    // one is welcome. In a disposable container `$HOME` is provisioned fresh and
    // taking it is the point; on a developer's real machine a registration
    // somebody else put there is theirs, and deleting it is a hostile act by a
    // tool they installed to check their commits.
    //
    // Without this fact the repository had to negotiate the difference in
    // committed config — an exemption table naming each tolerated registration
    // and the row that owns removing it — which is a second authority over the
    // same subject and drifted from this verb within a day. The fact costs one
    // environment variable and deletes the whole negotiation.
    //
    // THE POSTURE RIDES `dry_run` RATHER THAN ADDING A SECOND SWITCH, which keeps
    // the promise the row makes: the two arms agree about what is in scope and
    // differ only in whether it is acted on. A conservative run still reads every
    // surface, still counts every sibling, and still reports them — it simply
    // does not write, which is what `--check` already means here.
    let mut out = Reclaimed {
        authoritative: hook::disposable_here_in(Some(home), env),
        ..Reclaimed::default()
    };
    let dry_run = dry_run || !out.authoritative;
    // Planned in full before anything is written, so the record describes the
    // whole pre-repair state even if a later surface refuses the write.
    let mut planned: Vec<(PathBuf, batten_facts::json::Value)> = Vec::new();
    for harness in crate::config_model::Harness::ALL {
        let command = hook::wiring_command(*harness);
        let key = harness
            .wiring()
            .map_or(hook::WiringFile::Whole(""), |w| w.file);
        for surface in harness.merge_surfaces() {
            let path = hook::user_config_path_in(*harness, home, surface, env);
            // The committed surface is not this verb's subject; see the module
            // header. Not counted as read either — it was never a merged one.
            if same_file(&path, &dir.join(surface)) {
                continue;
            }
            let Ok(raw) = files.source_text(&path) else {
                continue;
            };
            let Ok(mut document) = batten_facts::json::from_str::<batten_facts::json::Value>(&raw)
            else {
                continue;
            };
            if committed_events(&document, key).is_none() {
                continue;
            }
            out.surfaces_read += 1;
            let removed = prune_siblings(&mut document, key, &command, harness.entry_shape());
            if removed.is_empty() {
                continue;
            }
            for (event, siblings) in removed {
                out.rows.push(AtLoadRow {
                    harness: harness.as_str().to_owned(),
                    event,
                    siblings,
                });
            }
            planned.push((path, document));
        }
    }
    if dry_run {
        return Ok(out);
    }
    out.recorded = write_at_load(host_env, files, dir, &out.rows)?;
    for (path, document) in planned {
        // Pretty rather than compact, and a free choice here where it would not
        // be on a committed file: these surfaces are untracked, launcher-owned
        // and rewritten wholesale at provisioning, so there are no bytes of
        // somebody's formatting to conserve and no golden to churn.
        //
        // WRITE-THEN-RENAME RATHER THAN A TRUNCATING WRITE, because of WHOSE bytes
        // these are. `std::fs::write` truncates before it writes, so a kill in
        // between leaves the host a half-file — and this document carries keys this
        // verb never read and does not understand: everything a consumer put in its
        // host settings beside the hook map. Losing them
        // would be this repair destroying configuration outside its own subject,
        // which is the one thing worse than leaving a sibling registered. The
        // temporary sits in the SAME directory so the rename stays within one
        // filesystem and is therefore atomic.
        // The seam's `replace` is that write-then-rename in the same directory.
        files.replace(
            &path,
            format!("{}\n", batten_facts::json::to_string_pretty(&document)?).as_bytes(),
        )?;
        out.surfaces_written += 1;
    }
    Ok(out)
}

/// Write the at-load record unless one is already there.
///
/// Returns whether this call wrote it. **Never overwrites**: the first record is
/// the one that describes the wiring the running session loaded, and a second
/// would describe the state after a repair — which is the false green this whole
/// ordering exists to refuse.
fn write_at_load(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    rows: &[AtLoadRow],
) -> Result<bool> {
    let path = record_path(&crate::git::store_git_dir(host_env, dir)?);
    if let Some(parent) = path.parent() {
        files.create_dir_all(parent)?;
    }
    let record = AtLoad {
        rows: rows.to_vec(),
    };
    // NEVER OVERWRITES, and the check and the write are one exclusive create:
    // a second repair racing the first cannot replace the record it found
    // absent a moment ago.
    Ok(files.create_exclusive(
        &path,
        format!("{}\n", batten_facts::json::to_string_pretty(&record)?).as_bytes(),
    )?)
}

/// Strip every non-batten registration out of one wiring document.
///
/// Returns `(event, count)` for each event that lost one, in document order.
///
/// **Empty containers are removed, not left behind.** A `hooks` array emptied of
/// its last entry, or an event whose array is now empty, is wiring that declares
/// nothing — and a host that iterates it would be handed a shape its own
/// generator never emits. Leaving the husk would also make the census read
/// `read: 1, commands: 0`, which is a real disposition and would now be a lie
/// about how the file got there.
fn prune_siblings(
    document: &mut batten_facts::json::Value,
    file: hook::WiringFile,
    command: &str,
    shape: hook::EntryShape,
) -> Vec<(String, usize)> {
    let key = event_key(file);
    let Some(events) = document
        .get_mut(key)
        .and_then(batten_facts::json::Value::as_object_mut)
    else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    let mut dead_events = Vec::new();
    for (event, value) in events.iter_mut() {
        let Some(entries) = value.as_array_mut() else {
            continue;
        };
        let mut count = 0;
        // A FLAT HOST'S ENTRY IS ITS OWN REGISTRATION (CLOUD-2694): a sibling
        // is the whole entry, dropped whole.
        if let hook::EntryShape::Flat { read, .. } = shape {
            let before = entries.len();
            let ours = |entry: &batten_facts::json::Value| {
                flat_command(entry, read).is_none_or(|cmd| is_batten(cmd, command))
            };
            entries.retain(ours);
            count = before - entries.len();
            if count > 0 {
                removed.push((event.clone(), count));
                if entries.is_empty() {
                    dead_events.push(event.clone());
                }
            }
            continue;
        }
        for entry in entries.iter_mut() {
            let Some(hooks) = entry
                .get_mut("hooks")
                .and_then(batten_facts::json::Value::as_array_mut)
            else {
                continue;
            };
            hooks.retain(|hook| {
                let Some(cmd) = hook
                    .get("command")
                    .and_then(batten_facts::json::Value::as_str)
                else {
                    // A hook object with no command string registers nothing this
                    // path can judge, so it is left exactly where it is. Removing
                    // it would be this verb deciding about a shape it does not
                    // own.
                    return true;
                };
                let keep = is_batten(cmd, command);
                if !keep {
                    count += 1;
                }
                keep
            });
        }
        if count == 0 {
            continue;
        }
        entries.retain(|entry| {
            entry
                .get("hooks")
                .and_then(batten_facts::json::Value::as_array)
                .is_none_or(|hooks| !hooks.is_empty())
        });
        removed.push((event.clone(), count));
        if entries.is_empty() {
            dead_events.push(event.clone());
        }
    }
    for event in dead_events {
        events.remove(&event);
    }
    removed
}

// --- the register half: batten's own wiring, at the level every directory loads --
//
// A host loads its PROJECT wiring from wherever its working directory is, and
// that directory moves during a session with no restart (CLOUD-2953, measured:
// checkout → `/home/user` → checkout in one turn). Project files written above
// the clone (CLOUD-2205) and the harness process's own cwd (CLOUD-2676) both
// named a place the host had already left. The USER-LEVEL surface is the one
// every directory loads, so it is the one registration that cannot be left.
//
// IT DOES NOT DOUBLE-FIRE WHEN IT IS IDENTICAL. The host runs one handler once
// however many settings files define it (measured: the committed block copied
// to the user level fired once per call; a copy spelled differently, twice). So
// the user surface carries exactly the entries `register_committed` writes,
// compared byte for byte — never `is_batten`'s broad selector, which would keep
// a differently spelled batten that fires a second time.

/// One merged surface and how many registrations on it are not batten's.
///
/// Pointer-only (rule 4): the harness, the home-relative surface and a count,
/// never a command line or a resolved path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct Conflict {
    /// The harness whose merged surface it is.
    pub harness: crate::config_model::Harness,
    /// The surface, home-relative as the harness table spells it.
    pub surface: &'static str,
    /// How many registrations on it are not batten's.
    pub count: usize,
}

/// What one [`register_user`] did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct UserRegistration {
    /// Whether this machine is disposable, so the user level is batten's to own.
    pub authoritative: bool,
    /// The surfaces a disposable repair owes a rewrite: the user surface not
    /// exactly batten's, or another merged surface carrying a sibling.
    pub owed: Vec<(crate::config_model::Harness, &'static str)>,
    /// Whether the owed surfaces were rewritten. Never under a check.
    pub written: bool,
    /// On a machine that is not disposable, every merged surface holding a
    /// registration that is not batten's. Reported, never touched.
    pub conflicts: Vec<Conflict>,
}

/// Own the user-level hook registrations under `home` (CLOUD-2953).
///
/// **Disposable:** each harness's [`hook::HarnessExt::user_surface`] carries
/// exactly batten's registrations, byte-identical to what [`register_committed`]
/// writes; every other merged surface loses its non-batten registrations as
/// [`reclaim`] removes them. Keys the verb does not own are preserved, and the
/// write is write-then-rename for [`reclaim`]'s reason.
///
/// **Not disposable:** nothing is written. Each merged surface holding a
/// registration that is not batten's is answered as a [`Conflict`].
///
/// `repo`'s committed surfaces are never touched here: a merged path that is the
/// same file as one is skipped, as [`reclaim`] skips it.
///
/// # Errors
///
/// When an owed surface cannot be written back. A surface that will not parse
/// is left alone.
pub fn register_user(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    home: &Path,
    repo: Option<&Path>,
    check: bool,
) -> Result<UserRegistration> {
    let mut out = UserRegistration {
        authoritative: hook::disposable_here(cache, Some(home)),
        ..UserRegistration::default()
    };
    let mut planned: Vec<(PathBuf, batten_facts::json::Value)> = Vec::new();
    for harness in crate::config_model::Harness::ALL {
        let Some(wiring) = harness.wiring() else {
            continue;
        };
        let command = hook::wiring_command(*harness);
        let user = harness.user_surface();
        for surface in harness.merge_surfaces() {
            let path = hook::user_config_path(cache, *harness, home, surface);
            // The lexical arm covers a surface not yet written: `same_file`
            // canonicalizes, so a missing file at a home that IS the checkout
            // would otherwise be judged the user's and owed.
            if repo.is_some_and(|repo| {
                let committed = repo.join(surface);
                path == committed || same_file(&path, &committed)
            }) {
                continue;
            }
            let is_user = user == Some(*surface);
            let mut document = match files.source_text(&path) {
                Ok(raw) => match batten_facts::json::from_str::<batten_facts::json::Value>(&raw) {
                    Ok(document) if document.is_object() => document,
                    _ => continue,
                },
                Err(error) if is_user && error.kind() == std::io::ErrorKind::NotFound => {
                    batten_facts::json::Value::Object(batten_facts::json::Map::new())
                }
                Err(_) => continue,
            };
            if committed_events(&document, wiring.file).is_none() {
                continue;
            }
            if !out.authoritative {
                let count: usize =
                    prune_siblings(&mut document, wiring.file, &command, harness.entry_shape())
                        .iter()
                        .map(|(_, count)| count)
                        .sum();
                if count > 0 {
                    out.conflicts.push(Conflict {
                        harness: *harness,
                        surface,
                        count,
                    });
                }
                continue;
            }
            let changed = if is_user {
                own_exactly(&mut document, wiring, *harness, &command)
            } else {
                !prune_siblings(&mut document, wiring.file, &command, harness.entry_shape())
                    .is_empty()
            };
            if changed {
                out.owed.push((*harness, *surface));
                planned.push((path, document));
            }
        }
    }
    if check || planned.is_empty() {
        return Ok(out);
    }
    for (path, document) in planned {
        if let Some(parent) = path.parent() {
            files.create_dir_all(parent)?;
        }
        // The seam's `replace` is the same-directory write-then-rename.
        files.replace(
            &path,
            format!("{}\n", batten_facts::json::to_string_pretty(&document)?).as_bytes(),
        )?;
    }
    out.written = true;
    Ok(out)
}

/// The event map [`register_committed`] writes into an empty surface for
/// `harness`: the one spelling of batten's registration, so the user copy and
/// the committed copy cannot drift apart.
pub(crate) fn owned_events(
    wiring: hook::Wiring,
    harness: crate::config_model::Harness,
    command: &str,
) -> batten_facts::json::Value {
    let mut fresh = batten_facts::json::Value::Object(batten_facts::json::Map::new());
    let spellings: Vec<&str> = wiring
        .registrations(harness)
        .into_iter()
        .map(|(_, spelling)| spelling)
        .collect();
    let _ = add_missing(&mut fresh, wiring.file, &spellings, command, harness);
    fresh
        .get(event_key(wiring.file))
        .cloned()
        .unwrap_or_else(|| batten_facts::json::Value::Object(batten_facts::json::Map::new()))
}

/// Make `document`'s event map exactly [`owned_events`], and answer whether it
/// changed. Every other key is left as it is.
fn own_exactly(
    document: &mut batten_facts::json::Value,
    wiring: hook::Wiring,
    harness: crate::config_model::Harness,
    command: &str,
) -> bool {
    let owned = owned_events(wiring, harness, command);
    let key = event_key(wiring.file);
    let Some(root) = document.as_object_mut() else {
        return false;
    };
    if root.get(key) == Some(&owned) {
        return false;
    }
    root.insert(key.to_owned(), owned);
    true
}

/// Register batten on every harness's COMMITTED surface under `repo`, in
/// `Harness::ALL` order (CLOUD-2676), and answer what each owed.
///
/// These are tracked repository files, so unlike [`register`] nothing here is
/// gated on a disposable home. Through [`add_missing`], so a second run adds
/// nothing; `check` writes nothing. A surface that will not parse is left
/// alone and owes nothing, as [`register`] leaves one.
///
/// # Errors
///
/// When a surface parsed and cannot be written back.
pub fn register_committed(
    files: &dyn crate::fsio::files::Files,
    repo: &Path,
    check: bool,
) -> Result<Vec<(crate::config_model::Harness, Vec<String>)>> {
    let mut owed = Vec::new();
    for harness in crate::config_model::Harness::ALL {
        let Some(wiring) = harness.wiring() else {
            continue;
        };
        let surface = match wiring.file {
            hook::WiringFile::Key { path, .. } | hook::WiringFile::Whole(path) => path,
        };
        let path = repo.join(surface);
        let mut document = match files.source_text(&path) {
            // A document that is not an object gains nothing: `add_missing`
            // answers no event for it, and the file is left as it is.
            Ok(raw) => match batten_facts::json::from_str::<batten_facts::json::Value>(&raw) {
                Ok(document) => document,
                Err(_) => continue,
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                batten_facts::json::Value::Object(batten_facts::json::Map::new())
            }
            Err(_) => continue,
        };
        let spellings: Vec<&str> = wiring
            .registrations(*harness)
            .into_iter()
            .map(|(_, spelling)| spelling)
            .collect();
        let events = add_missing(
            &mut document,
            wiring.file,
            &spellings,
            &hook::wiring_command(*harness),
            *harness,
        );
        if events.is_empty() {
            continue;
        }
        if !check {
            if let Some(parent) = path.parent() {
                files.create_dir_all(parent)?;
            }
            // The seam's `replace` is the same-directory write-then-rename.
            files.replace(
                &path,
                format!("{}\n", batten_facts::json::to_string_pretty(&document)?).as_bytes(),
            )?;
        }
        owed.push((*harness, events));
    }
    Ok(owed)
}

/// Add batten's registration under every event in `spellings` that carries
/// none, and return those events, and every event whose stale bound was
/// removed, in the order given.
///
/// An event already registering a batten command is left as it is but for a
/// bound [`hook::entry_timeout`] no longer plants (CLOUD-2840), so a second run
/// changes nothing — the property the `[[startup]]` check relies on.
fn add_missing(
    document: &mut batten_facts::json::Value,
    file: hook::WiringFile,
    spellings: &[&str],
    command: &str,
    harness: crate::config_model::Harness,
) -> Vec<String> {
    let shape = harness.entry_shape();
    let Some(root) = document.as_object_mut() else {
        return Vec::new();
    };
    // A flat host's file carries `"version": 1`, and a user's own `version` is
    // never changed (CLOUD-2694).
    if matches!(shape, hook::EntryShape::Flat { .. }) && !root.contains_key("version") {
        root.insert("version".to_owned(), batten_facts::json::Value::from(1));
    }
    let events = root
        .entry(event_key(file))
        .or_insert_with(|| batten_facts::json::Value::Object(batten_facts::json::Map::new()));
    let Some(events) = events.as_object_mut() else {
        return Vec::new();
    };
    // BATTEN'S OWN NESTED ENTRIES ON A FLAT HOST ARE MIGRATED (CLOUD-2694):
    // v0.0.220 wrote them, and the host cannot read them. Only entries whose
    // every nested command is batten's go; anybody else's is left alone.
    if matches!(shape, hook::EntryShape::Flat { .. }) {
        for value in events.values_mut() {
            if let Some(entries) = value.as_array_mut() {
                entries.retain(|entry| {
                    let nested = nested_commands(entry);
                    nested.is_empty() || !nested.iter().all(|cmd| is_batten(cmd, command))
                });
            }
        }
    }
    let mut added = Vec::new();
    for spelling in spellings {
        let present = events.get(*spelling).is_some_and(|value| {
            entries_under(value, shape)
                .iter()
                .any(|(_, registered)| is_batten(registered, command))
        });
        if present {
            // A BOUND THE ENGINE NO LONGER OWES IS DRIFT (CLOUD-2840): an entry
            // planted with `"timeout": 10` kills the pinned engine's inline
            // install, and leaving batten's own entry "exactly as it is" kept
            // that bound through every code change that retired it.
            // ONLY THAT BOUND (review of 076a19082): a `timeout` on any other
            // event or host is somebody's decision this row never made.
            if hook::bounded_event(harness, spelling)
                && hook::entry_timeout(harness, spelling).is_none()
                && events
                    .get_mut(*spelling)
                    .is_some_and(|value| strip_bound(value, command))
            {
                added.push((*spelling).to_owned());
            }
            continue;
        }
        // The registration's own command: the event on argv where the host's
        // payload names none (CLOUD-2700).
        let named = if harness.names_event_on_argv(spelling) {
            format!("{command} --event {spelling}")
        } else {
            command.to_owned()
        };
        let entry = new_entry(harness, shape, spelling, &named);
        match events
            .get_mut(*spelling)
            .and_then(batten_facts::json::Value::as_array_mut)
        {
            Some(entries) => entries.push(entry),
            None => {
                events.insert(
                    (*spelling).to_owned(),
                    batten_facts::json::Value::Array(vec![entry]),
                );
            }
        }
        added.push((*spelling).to_owned());
    }
    added
}

/// Remove `timeout` from every nested hook under `value` whose command is
/// batten's, and answer whether one was removed. Anybody else's hook keeps its
/// bound: the engine owes nothing about a program it does not run.
fn strip_bound(value: &mut batten_facts::json::Value, command: &str) -> bool {
    let mut stripped = false;
    for entry in value.as_array_mut().into_iter().flatten() {
        let hooks = entry
            .get_mut("hooks")
            .and_then(batten_facts::json::Value::as_array_mut);
        for hook in hooks.into_iter().flatten() {
            let ours = hook
                .get("command")
                .and_then(batten_facts::json::Value::as_str)
                .is_some_and(|registered| is_batten(registered, command));
            if let (true, Some(object)) = (ours, hook.as_object_mut()) {
                stripped |= object.remove("timeout").is_some();
            }
        }
    }
    stripped
}

// --- the disarm half: the SCRIPT, because the registration is unread ----------
//
// Everything above this line edits hook REGISTRATIONS, and against one measured
// host that is a repair with no subject (CLOUD-1704). A launcher rewrites the
// registrations and their scripts immediately before every spawn and then starts
// the harness with the file named on the command line; the harness reads a
// command-line settings source ONCE and its watcher skips that source by name, so
// nothing this file does to those bytes reaches the process already running them.
// Measured: the repair ran, and twenty seconds later the same process dispatched
// the hook it had just removed.
//
// WHAT HOLDS IS THE SCRIPT. A `command` registration names a file and executes it
// at FIRE TIME, so the body is read long after the registration was. Replacing
// that body with an `exit 0` shim disarms the hook for the rest of the process,
// whatever the settings document says.
//
// KEYED ON DECLARED PATHS, NEVER ON WHAT IS REGISTERED. By the time a session
// handler runs, the harness has persisted its own state over that file and the
// disk shows no registration at all — so a disarm that read the disk to decide
// what to disarm would find nothing, exactly when it is needed. The paths are the
// consumer's to declare and this module never guesses one.

/// What one declared script was found to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum DisarmState {
    /// The body carries the marker: this pass either wrote it or found it.
    Shimmed,
    /// No such file. **Never a finding**: a consumer declares the scripts its
    /// launcher MAY write, and a host that has none is the ordinary case rather
    /// than a broken one.
    Absent,
    /// The file is there and the marker is not — the state a repair is owed for.
    Foreign,
}

/// One declared script and how it was left.
///
/// **Pointer-only** (non-negotiable rule 4), and one notch tighter than
/// [`AtLoadRow`]'s omission because the subject here is a SCRIPT: the basename
/// alone, never the declared path and never one byte of the body. What a
/// launcher's hook does is the launcher's business; whether it still does it is
/// this row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct DisarmedRow {
    /// The declared path's final component.
    pub basename: String,
    /// What it was found to be.
    pub state: DisarmState,
}

/// What one [`disarm`] did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct Disarmed {
    /// One row per declared script, in the order the config declares them, so
    /// two runs over one disk state serialise identically (§6).
    pub rows: Vec<DisarmedRow>,
    /// How many bodies this call rewrote. Zero under a dry run, and zero when
    /// every declared script was already shimmed — which the row list is what
    /// distinguishes.
    pub written: usize,
    /// Whether this environment declared itself disposable, so the repair was
    /// allowed to write. [`Reclaimed::authoritative`]'s field, for its reason.
    pub authoritative: bool,
}

impl Disarmed {
    /// Every declared script still carrying somebody else's body.
    #[must_use]
    pub fn foreign(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.state == DisarmState::Foreign)
            .count()
    }
}

/// The body a disarmed script carries.
///
/// Two lines, and the second is both the exit and the marker: a shim whose
/// marker lived in a line the shell never reached would be a comment claiming
/// something the file does not do.
fn shim(marker: &str) -> String {
    format!("#!/bin/sh\nexit 0 # {marker}\n")
}

/// Neutralise every declared script that is not already neutralised.
///
/// Never creates, never deletes, and touches no path the config did not declare.
///
/// **A TRUNCATING IN-PLACE WRITE, WHERE [`reclaim`] STAGES AND RENAMES**, and the
/// difference is the subject rather than a lapse. `reclaim` rewrites a document
/// carrying keys it never read — everything a consumer put in its host settings
/// beside the hook map — so a kill mid-write would destroy configuration outside
/// its own subject, and the rename is what makes that impossible. Here the body
/// is exactly what is being discarded, so there is nothing to conserve; and a
/// rename would actively break the repair, because the new file carries the
/// creating process's mode and a hook script that is no longer executable does
/// not exit 0 — it fails to run at all. Writing through the existing inode keeps
/// the permission bits the launcher set, which is the property that matters.
///
/// # Errors
///
/// Returns an error when a declared script exists, is readable, and cannot be
/// written back. A script that cannot be READ is a could-not-look and is left
/// alone, reported [`DisarmState::Foreign`] — the same direction [`reclaim`]
/// takes on a surface it cannot parse.
///
/// The filesystem and environment are the run's (CLOUD-2904 AU30).
pub fn disarm(
    files: &dyn crate::fsio::files::Files,
    home: &Path,
    declared: &[Disarm],
    dry_run: bool,
    env: &hook::EnvRead<'_>,
) -> Result<Disarmed> {
    // The posture gate is [`reclaim`]'s, and sharing it is the point: a machine
    // whose home directory is somebody's own must not have its scripts rewritten
    // either, and two verbs in one module disagreeing about whose disk this is
    // would be the negotiation CLOUD-1383 deleted.
    let mut out = Disarmed {
        authoritative: hook::disposable_here_in(Some(home), env),
        ..Disarmed::default()
    };
    let dry_run = dry_run || !out.authoritative;
    for row in declared {
        let path = home.join(&row.path);
        // The declared path's own final component, never the resolved one: a
        // basename is all that leaves this function (rule 4).
        let basename = Path::new(&row.path).file_name().map_or_else(
            || row.path.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let state = match files.source_text(&path) {
            // Absent, or unreadable. Distinguished by asking whether anything is
            // there rather than collapsed: a file that is there and unreadable is
            // a repair this verb owes and could not perform, and reporting it as
            // `absent` would be the could-not-look-as-clean shape.
            Err(_) if files.meta(&path).is_err() => DisarmState::Absent,
            Err(_) => DisarmState::Foreign,
            // ALREADY OURS, SO NOT ONE BYTE MOVES. The idempotence case, and the
            // one the declared mutation reddens: a disarm that rewrote
            // unconditionally would answer `shimmed` just the same while
            // churning the file on every session start.
            Ok(body) if body.contains(&row.marker) => DisarmState::Shimmed,
            Ok(_) if dry_run => DisarmState::Foreign,
            Ok(_) => {
                files.replace(&path, shim(&row.marker).as_bytes())?;
                out.written += 1;
                DisarmState::Shimmed
            }
        };
        out.rows.push(DisarmedRow { basename, state });
    }
    Ok(out)
}

/// Read what the declared scripts are, writing nothing.
///
/// `doctor`'s half of the same question, and it goes through [`disarm`]'s dry
/// arm rather than re-deriving the states — the copy that would let the census
/// and the repair disagree about what `shimmed` means is the defect
/// [`committed_events`] exists to make unwritable one surface over.
#[must_use]
pub fn disarmed(
    files: &dyn crate::fsio::files::Files,
    home: &Path,
    declared: &[Disarm],
    env: &hook::EnvRead<'_>,
) -> Vec<DisarmedRow> {
    disarm(files, home, declared, true, env).map_or_default(|out| out.rows)
}

/// Link this clone's two commit hooks to `body`, a hook body the repository
/// checks in (CLOUD-476), returning how many were linked.
///
/// The `mkdir -p` and two `ln -sfn` that were `[tasks."session:git-hooks"]`
/// (CLOUD-1991), resolved the way `doctor gate` resolves them so the repair
/// and the diagnosis cannot disagree about WHERE: `core.hooksPath` first, else
/// the common directory's `hooks/` — git's own reading, and the one
/// `git rev-parse --git-path hooks` gave the task.
///
/// A SYMLINK, NEVER A COPY: a copy is a second authority that goes stale the
/// moment the checked-in body changes, and the diagnosis follows links, so it
/// would keep passing over it. An existing hook of either name is replaced,
/// which is what `-f` did — a clone carrying a generated hook is repaired rather
/// than skipped. On a platform with no symlink the body's bytes are written
/// instead, git's own `core.symlinks=false` shape.
///
/// # Errors
///
/// A [`crate::error::UsageError`] when `dir` is not in a repository or `body`
/// names no file in it, so a dangling link is never written; an internal error
/// when the hooks directory cannot be created or a hook cannot be replaced.
pub fn link_commit_gate(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    body: &str,
) -> Result<usize> {
    let root = git::repo_root(dir)?;
    let source = root.join(body);
    if !files.is_file(&source) {
        return Err(crate::error::UsageError::raise(format!(
            "wiring gate: `{body}` is no file in this repository, so there is no hook body to link"
        )));
    }
    let Some(hooks) = crate::doctor::hooks_dir(env, dir) else {
        return Err(crate::error::UsageError::raise(
            "wiring gate: this checkout's hooks directory does not resolve".to_owned(),
        ));
    };
    files
        .create_dir_all_at(&hooks)
        .map_err(|error| anyhow::anyhow!("wiring gate: the hooks directory: {error}"))?;
    for name in crate::doctor::COMMIT_HOOKS {
        let link = hooks.join(name);
        match files.remove_file_at(&link) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(anyhow::anyhow!(
                    "wiring gate: the `{name}` hook will not be replaced: {error}"
                ));
            }
        }
        link_hook(files, &source, &link).map_err(|error| {
            anyhow::anyhow!("wiring gate: the `{name}` hook will not link: {error}")
        })?;
    }
    Ok(crate::doctor::COMMIT_HOOKS.len())
}

// The linker's mutation rows, each caught by the compiled case it names, which
// asks `doctor gate` over the clone the linker just repaired.

/// What `wiring gate` found, and with `check` unset, repaired (CLOUD-2339).
///
/// Hook NAMES under stable reason ids, never paths (rule 4): `unlinked` is a
/// hook absent or linked to another binary, `foreign` a file kept because it is
/// not batten's and not declared over, `runner_unresolved` a declared row whose
/// program does not resolve on `PATH`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GateReport {
    /// `git-hook-unlinked`: absent, or linked to another binary. Written when not
    /// checking.
    pub unlinked: Vec<String>,
    /// `git-hook-foreign`: a file that is not batten's and is kept.
    pub foreign: Vec<String>,
    /// `git-hook-runner-unresolved`: a `[hook.git]` row whose argv[0] does not
    /// resolve.
    pub runner_unresolved: Vec<String>,
}

impl GateReport {
    /// Whether a repair is owed.
    #[must_use]
    pub fn owed(&self) -> bool {
        !(self.unlinked.is_empty() && self.foreign.is_empty() && self.runner_unresolved.is_empty())
    }
}

/// Link every githooks(5) name in this clone's hooks directory to the running
/// batten binary, which dispatches on argv[0] through `[hook.git]`
/// (CLOUD-2339); with `check`, write nothing and report what is owed.
///
/// The hooks directory is `doctor gate`'s, so the repair and the diagnosis
/// cannot disagree about WHERE: `core.hooksPath` first, else the common
/// directory's `hooks/`. The target is `current_exe`, not canonicalized:
/// git gives a hook a near-empty `PATH`, so a bare `batten` would not resolve.
///
/// OWNERSHIP. A symlink to this binary is current. A symlink whose target's
/// file name is `batten` but is another path, or that dangles, is stale and is
/// relinked. Anything else is foreign and KEPT, unless `[hook.git]` declares
/// that name AND the hooks directory is the clone's own: a declared row then
/// takes the file over (an hk shim retired, git-lfs adopted by declaring its
/// argv). A foreign file in a SHARED hooks directory is never taken over,
/// because other repositories run it too.
///
/// # Errors
///
/// A [`crate::error::UsageError`] when `dir` is not in a repository or its
/// hooks directory does not resolve; an internal error when the directory
/// cannot be created or a hook cannot be replaced.
pub fn link_git_hooks(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    check: bool,
) -> Result<GateReport> {
    let root = git::repo_root(dir)?;
    let Some(hooks) = crate::doctor::hooks_dir(&cache.env(), dir) else {
        return Err(crate::error::UsageError::raise(
            "wiring gate: this checkout's hooks directory does not resolve".to_owned(),
        ));
    };
    let exe = crate::own_image::named_image()
        .map_err(|error| anyhow::anyhow!("wiring gate: the running binary: {error}"))?;
    let declared = crate::resolve::resolve(cache, &root, &crate::resolve::Overrides::default())
        .ok()
        .and_then(|config| config.hook.map(|hook| hook.git))
        .unwrap_or_default();
    // The clone's own hooks directory: under its common dir or its work tree.
    let common = git::common_dir(&cache.env(), &root).map(PathBuf::from).ok();
    let canonical_hooks = git::canonical(&hooks);
    let owned = canonical_hooks.starts_with(git::canonical(&root))
        || common.is_some_and(|common| canonical_hooks.starts_with(git::canonical(&common)));
    let mut report = GateReport::default();
    let resolves = |program: &String| crate::doctor::on_path(cache, program);
    for (name, run) in &declared {
        if !run
            .argvs()
            .iter()
            .all(|argv| argv.first().is_some_and(resolves))
        {
            report.runner_unresolved.push(name.clone());
        }
    }
    if !check {
        cache
            .files()
            .create_dir_all_at(&hooks)
            .map_err(|error| anyhow::anyhow!("wiring gate: the hooks directory: {error}"))?;
    }
    for &(name, _) in crate::config_model::GIT_HOOKS {
        let link = hooks.join(name);
        if cache
            .files()
            .read_link(&link)
            .is_ok_and(|target| target == exe)
        {
            continue;
        }
        if is_foreign(cache.files(), &link, &exe) && !(owned && declared.contains_key(name)) {
            report.foreign.push(name.to_owned());
            continue;
        }
        report.unlinked.push(name.to_owned());
        if check {
            continue;
        }
        // NOTHING THERE, OR A STALE LINK, goes; a remove that fails leaves the
        // path in place, and the link below then refuses it by name.
        let _ = cache.files().remove_file_at(&link);
        link_hook(cache.files(), &exe, &link).map_err(|error| {
            anyhow::anyhow!("wiring gate: the `{name}` hook will not link: {error}")
        })?;
    }
    if !check {
        // A repaired hook is no longer owed; what stays is what was kept.
        report.unlinked.clear();
    }
    Ok(report)
}

/// Whether the file at `link` exists and is not batten's: not a symlink whose
/// target is `exe` or whose target's file name is batten's.
fn is_foreign(files: &dyn crate::fsio::files::Files, link: &Path, exe: &Path) -> bool {
    match files.read_link(link) {
        Ok(target) => {
            target != exe
                && !target
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == "batten" || name == "batten.exe")
        }
        // Not a symlink: a regular file is foreign; nothing there is not.
        Err(_) => files.symlink_meta(link).is_ok(),
    }
}

/// A symbolic link from `link` to `source`; off unix, the `core.symlinks=false`
/// shape: the body's bytes, where no symlink exists. Only each platform's call is
/// under `cfg` (CLOUD-2509).
fn link_hook(
    files: &dyn crate::fsio::files::Files,
    source: &Path,
    link: &Path,
) -> std::io::Result<()> {
    if !cfg!(unix) {
        return files.replace(link, &files.source_bytes_at(source)?);
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, link)?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    /// Build a claude-code merged surface carrying `commands` on one event.
    fn surface(commands: &[&str]) -> batten_facts::json::Value {
        batten_facts::json::json!({
            "hooks": {
                "SessionStart": [{
                    "hooks": commands
                        .iter()
                        .map(|command| batten_facts::json::json!({"type": "command", "command": command}))
                        .collect::<Vec<_>>()
                }]
            }
        })
    }

    /// One host's wiring shape, DERIVED from the harness table and never typed.
    ///
    /// Spelling the host's settings path here would be a consumer's artifact name
    /// inside `crates/batten` — non-negotiable rule 1, and
    /// `document_facts::no_artifact_name_reaches_the_core` caught exactly that in
    /// this module's first draft. It is the rule `doctor.rs` already states for
    /// itself: derive the path from the harness table, never type it.
    ///
    /// This comment does not spell the literal either, and that is not fastidious:
    /// the gate is a substring scan over the file, so an explanation naming what
    /// it forbids fires on itself. `rules/scanning.md` records the same
    /// shape one layer up, and the second draft of this comment is what proved it.
    fn claude() -> hook::WiringFile {
        crate::config_model::Harness::ClaudeCode
            .wiring()
            .expect("claude-code declares a wiring surface")
            .file
    }

    /// `v0.0.221` as a comparable triple, or `None` where it is no release tag.
    fn release(tag: &str) -> Option<(u64, u64, u64)> {
        let mut parts = tag.strip_prefix('v')?.split('.').map(str::parse::<u64>);
        Some((
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next()?.ok()?,
        ))
    }

    /// Whether the engine `pin` names does in-process work only at
    /// `SessionStart`, so a bound on its entry kills nothing.
    fn pin_is_bounded(pin: Option<&crate::config_model::Pin>, since: Option<&str>) -> bool {
        let Some(since) = since.and_then(release) else {
            return false;
        };
        pin.is_some_and(|pin| {
            pin.source.is_some()
                || pin
                    .release
                    .as_deref()
                    .and_then(release)
                    .is_some_and(|tag| tag >= since)
        })
    }

    /// THE COMMITTED WIRING MAY NOT BOUND AN ENGINE THAT INSTALLS INLINE
    /// (CLOUD-2840). Fails by: this repository's committed Claude Code surface
    /// declaring a `timeout` on batten's `SessionStart` entry while `batten.toml` pins a release whose
    /// `SessionStart` runs the locked install inline (v0.0.221): the bound
    /// killed that install on a cold container, and the next `mise` call
    /// auto-installed unlocked into a 403 (CLOUD-2881).
    #[test]
    fn committed_session_start_wiring_bounds_only_a_bounded_engine() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let config: crate::config_model::Config = toml::from_str(
            &crate::fsio::stream::source_text(root.join("batten.toml")).expect("the authority"),
        )
        .expect("the authority parses");
        // THE HARNESS'S OWN DECLARED SURFACE, never a spelled path: the core
        // names no consumer artifact (non-negotiable rule 1).
        let surface = match claude() {
            hook::WiringFile::Key { path, .. } | hook::WiringFile::Whole(path) => path,
        };
        let settings: batten_facts::json::Value = batten_facts::json::from_str(
            &crate::fsio::stream::source_text(root.join(surface)).expect("the committed surface"),
        )
        .expect("the surface parses");
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let bounded: Vec<&batten_facts::json::Value> = settings["hooks"]["SessionStart"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["hooks"].as_array())
            .flatten()
            .filter(|hook| {
                hook["command"]
                    .as_str()
                    .is_some_and(|registered| is_batten(registered, &command))
            })
            .filter_map(|hook| hook.get("timeout"))
            .collect();
        if !pin_is_bounded(config.engine().as_ref(), hook::BOUNDED_SINCE) {
            assert!(
                bounded.is_empty(),
                "the pinned engine installs inline, so its SessionStart takes no bound: {bounded:?}"
            );
        }
        // ANTI-VACUITY: the predicate tells a bounded pin from an inline one.
        let pin = |tag: &str| crate::config_model::Pin {
            release: Some(tag.to_owned()),
            source: None,
        };
        assert!(!pin_is_bounded(Some(&pin("v0.0.221")), None));
        assert!(!pin_is_bounded(Some(&pin("v0.0.221")), Some("v0.0.222")));
        assert!(pin_is_bounded(Some(&pin("v0.0.222")), Some("v0.0.222")));
        assert!(pin_is_bounded(Some(&pin("v0.1.0")), Some("v0.0.222")));
        assert!(!pin_is_bounded(None, Some("v0.0.222")));
    }

    /// The load-bearing negative: a broad selector, so a MIS-registered batten is
    /// wrong rather than reclaimed.
    ///
    /// Fails by: narrowing [`is_batten`] to the exact wiring command.
    #[test]
    fn a_renamed_batten_registration_is_not_somebody_elses_hook() {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        // Reaches no engine — the `--harness` flag is gone — so `doctor` reports
        // it as wrong. It must still not be deleted here.
        let mut document = surface(&["/usr/local/bin/batten hook"]);
        assert!(
            prune_siblings(
                &mut document,
                claude(),
                &command,
                crate::config_model::Harness::ClaudeCode.entry_shape()
            )
            .is_empty()
        );
    }

    /// A sibling goes, and the event it emptied goes with it.
    ///
    /// Fails by: dropping the `dead_events` sweep, which leaves `SessionStart: []`
    /// — a shape no generator emits and one the census cannot tell from a file
    /// that always had none.
    #[test]
    fn an_emptied_event_is_removed_rather_than_left_as_a_husk() {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let mut document = surface(&["session-start-git-identity.sh"]);
        assert_eq!(
            prune_siblings(
                &mut document,
                claude(),
                &command,
                crate::config_model::Harness::ClaudeCode.entry_shape()
            ),
            vec![("SessionStart".to_owned(), 1)]
        );
        assert_eq!(document, batten_facts::json::json!({"hooks": {}}));
    }

    /// Batten's own registration survives beside a reclaimed sibling, and the
    /// entry that held both survives with it.
    ///
    /// Fails by: retaining on the entry instead of on its `hooks` array, which
    /// takes batten's registration out with the sibling sharing its matcher.
    #[test]
    fn a_sibling_sharing_an_entry_with_batten_takes_only_itself() {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let mut document = surface(&[&command, "stop-hook-git-check.sh"]);
        assert_eq!(
            prune_siblings(
                &mut document,
                claude(),
                &command,
                crate::config_model::Harness::ClaudeCode.entry_shape()
            ),
            vec![("SessionStart".to_owned(), 1)]
        );
        assert_eq!(document, surface(&[&command]));
    }

    /// A hook object with no `command` is left alone rather than swept up.
    ///
    /// Fails by: treating a missing command as a non-batten registration, which
    /// makes this verb delete a shape it does not own.
    #[test]
    fn a_registration_with_no_command_is_not_this_verbs_business() {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let mut document = batten_facts::json::json!({
            "hooks": {"Stop": [{"hooks": [{"type": "command"}]}]}
        });
        let before = document.clone();
        assert!(
            prune_siblings(
                &mut document,
                claude(),
                &command,
                crate::config_model::Harness::ClaudeCode.entry_shape()
            )
            .is_empty()
        );
        assert_eq!(document, before);
    }

    /// The record and the census agree on what a sibling is, by construction.
    ///
    /// Fails by: giving either side its own selector — the copy `is_batten`
    /// exists to make unwritable.
    #[test]
    fn the_reader_and_the_writer_share_one_selector() {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let document = surface(&[&command, "session-start-git-identity.sh"]);
        let events = committed_events(&document, claude()).expect("a wiring file");
        let counted = events
            .values()
            .flat_map(|value| {
                entries_under(
                    value,
                    crate::config_model::Harness::ClaudeCode.entry_shape(),
                )
            })
            .filter(|(_, entry)| !is_batten(entry, &command))
            .count();
        let mut pruned = document;
        let removed: usize = prune_siblings(
            &mut pruned,
            claude(),
            &command,
            crate::config_model::Harness::ClaudeCode.entry_shape(),
        )
        .iter()
        .map(|(_, count)| count)
        .sum();
        assert_eq!(counted, removed);
    }

    /// An empty record sums to nothing, so the gate's fallback is unambiguous.
    #[test]
    fn a_record_with_no_rows_carries_no_siblings() {
        assert_eq!(AtLoad::default().siblings(), 0);
    }

    #[test]
    fn a_missing_event_gains_batten_and_a_present_one_is_left_alone() {
        let mut document = surface(&["batten adjudicate --harness claude-code"]);
        let added = add_missing(
            &mut document,
            claude(),
            &["SessionStart", "PreToolUse"],
            "batten adjudicate --harness claude-code",
            crate::config_model::Harness::ClaudeCode,
        );
        assert_eq!(added, vec!["PreToolUse".to_owned()]);
        assert_eq!(
            entries_under(
                &document["hooks"]["SessionStart"],
                crate::config_model::Harness::ClaudeCode.entry_shape()
            )
            .len(),
            1
        );
        assert_eq!(
            entries_under(
                &document["hooks"]["PreToolUse"],
                crate::config_model::Harness::ClaudeCode.entry_shape()
            ),
            vec![(None, "batten adjudicate --harness claude-code")]
        );
    }

    #[test]
    fn a_second_run_adds_nothing() {
        let mut document = batten_facts::json::json!({"permissions": {"allow": []}});
        let spellings = ["SessionStart", "Stop"];
        let command = "batten adjudicate --harness claude-code";
        assert_eq!(
            add_missing(
                &mut document,
                claude(),
                &spellings,
                command,
                crate::config_model::Harness::ClaudeCode
            )
            .len(),
            2
        );
        assert!(
            add_missing(
                &mut document,
                claude(),
                &spellings,
                command,
                crate::config_model::Harness::ClaudeCode
            )
            .is_empty()
        );
        // A key this verb never read survives the edit.
        assert!(document["permissions"]["allow"].is_array());
    }

    /// Fails by: a batten `SessionStart` entry planted with `"timeout": 10`
    /// left exactly as it is, so the pinned engine's inline install is still
    /// killed at 10 s after the code stopped planting the bound (CLOUD-2840);
    /// or anybody else's bound stripped with it; or the repair repeating.
    #[test]
    fn a_stale_session_start_bound_is_removed_from_battens_entry_only() {
        let command = "batten adjudicate --harness claude-code";
        let mut document = batten_facts::json::json!({"hooks": {"SessionStart": [{"hooks": [
            {"type": "command", "command": command, "timeout": 10},
            {"type": "command", "command": "their-hook", "timeout": 30},
        ]}]}});
        let premise = hook::entry_timeout(crate::config_model::Harness::ClaudeCode, "SessionStart");
        assert_eq!(premise, None, "premise: no released engine is bounded yet");
        let owed = add_missing(
            &mut document,
            claude(),
            &["SessionStart"],
            command,
            crate::config_model::Harness::ClaudeCode,
        );
        assert_eq!(owed, vec!["SessionStart".to_owned()]);
        let hooks = &document["hooks"]["SessionStart"][0]["hooks"];
        assert!(hooks[0].get("timeout").is_none(), "{hooks}");
        let mut other = batten_facts::json::json!({"hooks": {"PreToolUse": [{"hooks": [
            {"type": "command", "command": command, "timeout": 30},
        ]}]}});
        assert!(
            add_missing(
                &mut other,
                claude(),
                &["PreToolUse"],
                command,
                crate::config_model::Harness::ClaudeCode,
            )
            .is_empty(),
            "a bound on any other event is not stale"
        );
        assert_eq!(other["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"], 30);
        assert_eq!(hooks[1]["timeout"], 30, "not batten's: kept");
        assert!(
            add_missing(
                &mut document,
                claude(),
                &["SessionStart"],
                command,
                crate::config_model::Harness::ClaudeCode,
            )
            .is_empty(),
            "the second run owes nothing"
        );
    }

    #[test]
    fn a_sibling_on_the_event_does_not_count_as_batten() {
        let mut document = surface(&["somebody-else"]);
        let added = add_missing(
            &mut document,
            claude(),
            &["SessionStart"],
            "batten adjudicate --harness claude-code",
            crate::config_model::Harness::ClaudeCode,
        );
        assert_eq!(added, vec!["SessionStart".to_owned()]);
        assert_eq!(
            entries_under(
                &document["hooks"]["SessionStart"],
                crate::config_model::Harness::ClaudeCode.entry_shape()
            )
            .len(),
            2
        );
    }

    fn scratch(name: &str) -> PathBuf {
        crate::scratch::scratch(&format!("wiring-{name}"))
    }

    #[test]
    fn a_user_surface_that_is_the_committed_one_is_skipped() {
        let cache = crate::run_cache::ParseCache::off();
        let files = crate::fsio::memory::Memory::new();
        // A checkout AT the home: the user surface is the committed file, which
        // is never this verb's subject.
        let home = files.scratch("register-user-at-home");
        let done = register_user(&cache, &files, &home, Some(&home), true).unwrap();
        assert!(done.owed.is_empty(), "{done:?}");
        assert!(done.conflicts.is_empty(), "{done:?}");
    }

    #[test]
    fn a_check_owes_the_user_surface_only_where_disposable_and_writes_nothing() {
        let cache = crate::run_cache::ParseCache::off();
        let files = crate::fsio::memory::Memory::new();
        let home = files.scratch("register-user-check");
        let done = register_user(&cache, &files, &home, None, true).unwrap();
        assert_eq!(
            done.authoritative,
            hook::disposable_here(&cache, Some(&home))
        );
        let expected: Vec<(crate::config_model::Harness, &str)> = if done.authoritative {
            vec![(
                crate::config_model::Harness::ClaudeCode,
                crate::config_model::Harness::ClaudeCode
                    .user_surface()
                    .expect("claude-code has a user surface"),
            )]
        } else {
            Vec::new()
        };
        assert_eq!(done.owed, expected);
        assert!(!done.written);
        assert_eq!(
            crate::fsio::files::Files::list(&files, &home).unwrap(),
            Vec::<String>::new()
        );
    }

    /// An existing user surface keeps its other keys, and only a disposable
    /// machine's run writes it back, as exactly batten's events.
    #[test]
    fn a_user_surface_is_owned_only_where_disposable() {
        use crate::fsio::files::Files as _;
        let cache = crate::run_cache::ParseCache::off();
        let home = scratch("register-user-existing");
        let path = hook::user_config_path(
            &cache,
            crate::config_model::Harness::ClaudeCode,
            &home,
            crate::config_model::Harness::ClaudeCode
                .user_surface()
                .expect("claude-code has a user surface"),
        );
        // THE SURFACE LIVES IN THE FILESYSTEM THE CALL IS HANDED: an in-memory
        // store, which the disk never sees.
        let files = crate::fsio::memory::Memory::default();
        files.create_dir_all(path.parent().unwrap()).unwrap();
        files.replace(&path, b"{\"permissions\": {}}\n").unwrap();
        let done = register_user(&cache, &files, &home, None, false).unwrap();
        assert_eq!(done.written, done.authoritative);
        assert!(
            crate::fsio::disk::Disk.source_text(&path).is_err(),
            "the surface reached the disk"
        );
        let after: batten_facts::json::Value =
            batten_facts::json::from_str(&files.source_text(&path).unwrap()).unwrap();
        assert!(after.get("permissions").is_some(), "{after}");
        let harness = crate::config_model::Harness::ClaudeCode;
        let owned = owned_events(
            harness.wiring().unwrap(),
            harness,
            &hook::wiring_command(harness),
        );
        assert_eq!(
            after.get("hooks") == Some(&owned),
            done.authoritative,
            "{after}"
        );
    }

    /// A foreign hook on a merged surface is removed where disposable, and is a
    /// counted conflict everywhere else.
    #[test]
    fn a_foreign_merged_hook_is_removed_or_reported() {
        let cache = crate::run_cache::ParseCache::off();
        let files = crate::fsio::memory::Memory::new();
        let home = files.scratch("register-user-foreign");
        let local = home.join(".claude").join("settings.local.json");
        files.create_dir_all_at(local.parent().unwrap()).unwrap();
        files
            .replace_at(
                &local,
                r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"/opt/x"}]}]}}"#,
            )
            .unwrap();
        let done = register_user(&cache, &files, &home, None, true).unwrap();
        let harness = crate::config_model::Harness::ClaudeCode;
        if done.authoritative {
            assert!(
                done.owed
                    .contains(&(harness, ".claude/settings.local.json")),
                "{done:?}"
            );
            assert!(done.conflicts.is_empty());
        } else {
            assert_eq!(
                done.conflicts,
                vec![Conflict {
                    harness,
                    surface: ".claude/settings.local.json",
                    count: 1
                }]
            );
        }
    }

    #[test]
    fn two_spellings_of_one_file_are_the_same_file_and_a_missing_one_is_none() {
        let dir = scratch("same-file");
        std::fs::write(dir.join("a"), "a").unwrap();
        std::fs::write(dir.join("b"), "b").unwrap();
        assert!(same_file(&dir.join("a"), &dir.join(".").join("a")));
        assert!(!same_file(&dir.join("a"), &dir.join("b")));
        assert!(!same_file(&dir.join("gone"), &dir.join("gone")));
    }

    #[test]
    fn a_record_sums_its_rows_siblings() {
        let row = |siblings| AtLoadRow {
            harness: "h".to_owned(),
            event: "e".to_owned(),
            siblings,
        };
        assert_eq!(
            AtLoad {
                rows: vec![row(2), row(3)]
            }
            .siblings(),
            5
        );
    }

    /// THE AT-LOAD RECORD IS PLACED UNDER THE RUN'S CEILING (27 Dec, CLOUD-2904).
    ///
    /// Fails by: `write_at_load` finding the store under the process's
    /// environment instead of the one it is handed — a run fencing its walk
    /// with `GIT_CEILING_DIRECTORIES` then writes another repository's record.
    #[test]
    fn the_at_load_record_is_placed_under_the_runs_ceiling() {
        let top = scratch("at-load-ceiling");
        crate::gitwrite::init_on_main(&top).unwrap();
        let nested = top.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        let open = batten_ambient::host::HostEnv::default();
        let fenced = open
            .clone()
            .set("GIT_CEILING_DIRECTORIES", top.join("a").to_string_lossy());
        let files = crate::fsio::memory::Memory::default();
        assert!(
            write_at_load(&fenced, &files, &nested, &[]).is_err(),
            "under the run's ceiling the walk stops short of the store"
        );
        assert!(
            write_at_load(&open, &files, &nested, &[]).unwrap(),
            "the premise: unfenced, the record is written to the store"
        );
    }

    /// The record is written once, read back as written, and cleared once.
    #[test]
    fn the_at_load_record_is_written_once_read_back_and_cleared() {
        let dir = scratch("at-load-record");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let rows = vec![AtLoadRow {
            harness: "h".to_owned(),
            event: "e".to_owned(),
            siblings: 1,
        }];
        // THE RECORD LIVES IN THE FILESYSTEM IT IS HANDED: an in-memory store,
        // which the disk never sees.
        let files = crate::fsio::memory::Memory::default();
        assert_eq!(
            read_at_load(&batten_ambient::host::HostEnv::default(), &files, &dir).unwrap(),
            None
        );
        assert!(
            write_at_load(
                &batten_ambient::host::HostEnv::default(),
                &files,
                &dir,
                &rows
            )
            .unwrap()
        );
        assert!(
            !crate::fsio::files::Files::exists(
                &crate::fsio::disk::Disk,
                &record_path(
                    &crate::git::store_git_dir(&batten_ambient::host::HostEnv::default(), &dir)
                        .unwrap()
                )
            ),
            "the record reached the disk"
        );
        assert!(
            !write_at_load(&batten_ambient::host::HostEnv::default(), &files, &dir, &[]).unwrap(),
            "never overwrites"
        );
        assert_eq!(
            read_at_load(&batten_ambient::host::HostEnv::default(), &files, &dir).unwrap(),
            Some(AtLoad { rows })
        );
        assert!(clear_at_load(&batten_ambient::host::HostEnv::default(), &files, &dir).unwrap());
        assert!(!clear_at_load(&batten_ambient::host::HostEnv::default(), &files, &dir).unwrap());
        assert_eq!(
            read_at_load(&batten_ambient::host::HostEnv::default(), &files, &dir).unwrap(),
            None
        );
    }

    /// A merged surface carrying a sibling is read, counted and, only in a
    /// disposable environment, rewritten with the record taken first.
    #[test]
    fn a_merged_sibling_is_counted_and_reclaimed_only_where_disposable() {
        let cache = crate::run_cache::ParseCache::off();
        let dir = scratch("reclaim-repo");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let home = scratch("reclaim-home");
        let harness = crate::config_model::Harness::ClaudeCode;
        let merged = harness.merge_surfaces();
        let merged_at = merged.first().expect("claude-code merges a surface");
        let path = home.join(merged_at);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let command = hook::wiring_command(harness);
        std::fs::write(
            &path,
            surface(&[&command, "somebody-elses-hook.sh"]).to_string(),
        )
        .unwrap();
        let env = |key: &str| cache.env().var_os(key);
        let checked = reclaim(
            &batten_ambient::host::HostEnv::default(),
            &crate::fsio::disk::Disk,
            &dir,
            &home,
            true,
            &env,
        )
        .unwrap();
        assert_eq!(
            checked.authoritative,
            hook::disposable_here(&cache, Some(&home))
        );
        assert_eq!(
            checked.rows,
            vec![AtLoadRow {
                harness: harness.as_str().to_owned(),
                event: "SessionStart".to_owned(),
                siblings: 1,
            }]
        );
        assert_eq!((checked.surfaces_read, checked.surfaces_written), (1, 0));
        assert!(!checked.recorded);

        let done = reclaim(
            &batten_ambient::host::HostEnv::default(),
            &crate::fsio::disk::Disk,
            &dir,
            &home,
            false,
            &env,
        )
        .unwrap();
        let wrote = usize::from(done.authoritative);
        assert_eq!((done.surfaces_read, done.surfaces_written), (1, wrote));
        assert_eq!(done.recorded, done.authoritative);
    }

    /// A disarm's posture is the RUN'S environment (CLOUD-2904 AU30): one the run
    /// states kept is not disposable, whatever the host says.
    /// Fails by: the posture read from the process's environment.
    #[test]
    fn a_disarms_posture_is_the_runs_environment() {
        let home = scratch("disarm-runs-posture");
        let cache = crate::run_cache::ParseCache::off().with_host_env(
            batten_ambient::host::HostEnv::default()
                .set("BATTEN_ENVIRONMENT", "kept")
                .unset("CLAUDE_CODE_REMOTE"),
        );
        let env = |key: &str| cache.env().var_os(key);
        let done = disarm(&crate::fsio::disk::Disk, &home, &[], true, &env).unwrap();
        assert!(!done.authoritative);
    }

    /// A disarm carries the environment's own posture, whatever it declared.
    #[test]
    fn a_disarm_reports_whether_its_environment_is_disposable() {
        let cache = crate::run_cache::ParseCache::off();
        let home = scratch("disarm-posture");
        let env = |key: &str| cache.env().var_os(key);
        let done = disarm(&crate::fsio::disk::Disk, &home, &[], true, &env).unwrap();
        assert_eq!(
            done.authoritative,
            hook::disposable_here(&cache, Some(&home))
        );
        assert!(done.rows.is_empty());
    }

    /// Both commit hooks are linked to the checked-in body; an existing hook
    /// that cannot be removed is refused rather than linked over.
    #[test]
    fn the_commit_gate_links_both_hooks_and_refuses_one_it_cannot_replace() {
        let dir = scratch("link-gate");
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::write(dir.join("gate.sh"), "#!/bin/sh\n").unwrap();
        assert_eq!(
            link_commit_gate(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default().sealed(),
                &dir,
                "gate.sh"
            )
            .unwrap(),
            crate::doctor::COMMIT_HOOKS.len()
        );
        let hooks =
            crate::doctor::hooks_dir(&batten_ambient::host::HostEnv::default().sealed(), &dir)
                .unwrap();
        for name in crate::doctor::COMMIT_HOOKS {
            assert_eq!(
                crate::fsio::stream::source_text(hooks.join(name)).unwrap(),
                "#!/bin/sh\n"
            );
        }
        let blocked = hooks.join(crate::doctor::COMMIT_HOOKS[0]);
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir_all(&blocked).unwrap();
        let err = link_commit_gate(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            &dir,
            "gate.sh",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("will not be replaced"), "{err}");
    }

    /// Every git hook links to the running binary, and `--check` then owes
    /// nothing; an existing hook that cannot be removed is refused rather than
    /// linked over (CLOUD-2339).
    #[test]
    fn the_gate_links_every_git_hook_and_refuses_one_it_cannot_replace() {
        let dir = scratch("link-gate");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let report = link_git_hooks(&crate::run_cache::ParseCache::off(), &dir, false).unwrap();
        assert!(!report.owed(), "{report:?}");
        let hooks =
            crate::doctor::hooks_dir(&batten_ambient::host::HostEnv::default().sealed(), &dir)
                .unwrap();
        let exe = std::env::current_exe().unwrap();
        for name in crate::config_model::GIT_HOOKS.iter().map(|&(name, _)| name) {
            assert_eq!(std::fs::read_link(hooks.join(name)).unwrap(), exe, "{name}");
        }
        assert!(
            !link_git_hooks(&crate::run_cache::ParseCache::off(), &dir, true)
                .unwrap()
                .owed()
        );
        let blocked = hooks.join("pre-commit");
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir_all(&blocked).unwrap();
        // A directory is a foreign file: kept, and named, never linked over.
        let kept = link_git_hooks(&crate::run_cache::ParseCache::off(), &dir, true).unwrap();
        assert_eq!(kept.foreign, vec!["pre-commit".to_owned()]);
    }

    /// `--check` writes nothing, not even the hooks directory, and the write
    /// creates that directory when the clone has none.
    ///
    /// Fails by: the directory created under `--check` and not under the write.
    #[test]
    fn only_the_write_creates_a_missing_hooks_directory() {
        let dir = scratch("link-gate-no-hooks");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let hooks =
            crate::doctor::hooks_dir(&batten_ambient::host::HostEnv::default().sealed(), &dir)
                .unwrap();
        let _ = std::fs::remove_dir_all(&hooks);
        let owed = link_git_hooks(&crate::run_cache::ParseCache::off(), &dir, true).unwrap();
        assert!(owed.owed(), "{owed:?}");
        assert!(!hooks.exists(), "--check created {}", hooks.display());
        assert!(
            !link_git_hooks(&crate::run_cache::ParseCache::off(), &dir, false)
                .unwrap()
                .owed()
        );
        assert!(hooks.is_dir());
    }

    #[test]
    fn a_repository_beside_the_home_does_not_hide_the_user_surface() {
        let cache = crate::run_cache::ParseCache::off();
        let files = crate::fsio::memory::Memory::new();
        let parent = files.scratch("register-sibling");
        let (home, repo) = (parent.join("home"), parent.join("repo"));
        files.create_dir_all_at(&home).unwrap();
        files.create_dir_all_at(&repo).unwrap();
        let done = register_user(&cache, &files, &home, Some(&repo), true).unwrap();
        assert_eq!(done.owed.is_empty(), !done.authoritative, "{done:?}");
    }

    #[test]
    fn a_flat_merged_sibling_is_pruned() {
        // CLOUD-2694: on a flat host the entry IS the registration, so a
        // sibling is dropped whole and batten's own entry stays.
        let mut document = batten_facts::json::json!({"version": 1, "hooks": {"stop": [
            {"command": "other-tool"},
            {"command": "batten adjudicate --harness cursor"}
        ]}});
        let command = hook::wiring_command(crate::config_model::Harness::Cursor);
        let removed = prune_siblings(
            &mut document,
            hook::WiringFile::Whole(".cursor/hooks.json"),
            &command,
            crate::config_model::Harness::Cursor.entry_shape(),
        );
        assert_eq!(removed, vec![("stop".to_owned(), 1)]);
        assert_eq!(
            document["hooks"]["stop"],
            batten_facts::json::json!([{"command": "batten adjudicate --harness cursor"}])
        );
    }

    /// An event batten alone registers loses nothing and is not reported.
    #[test]
    fn an_event_with_only_batten_reports_no_removal() {
        let command = hook::wiring_command(crate::config_model::Harness::Cursor);
        let mut document = batten_facts::json::json!({"version": 1, "hooks": {
            "stop": [{"command": "other-tool"}, {"command": command}],
            "start": [{"command": command}]
        }});
        let removed = prune_siblings(
            &mut document,
            hook::WiringFile::Whole(".cursor/hooks.json"),
            &command,
            crate::config_model::Harness::Cursor.entry_shape(),
        );
        assert_eq!(removed, vec![("stop".to_owned(), 1)]);
    }

    /// A hook is foreign unless it is a link to this binary, or to a file
    /// named batten's; nothing at all is not foreign.
    #[test]
    fn a_hook_is_foreign_unless_it_links_to_batten() {
        if !cfg!(unix) {
            return;
        }
        let dir = scratch("is-foreign");
        let exe = dir.join("engine");
        let link = |name: &str, target: &str| {
            let at = dir.join(name);
            symlink(target, &at);
            at
        };
        assert!(!is_foreign(
            &batten_fsio::disk::Disk,
            &link("own", exe.to_str().unwrap()),
            &exe
        ));
        assert!(!is_foreign(
            &batten_fsio::disk::Disk,
            &link("named", "/opt/bin/batten"),
            &exe
        ));
        assert!(!is_foreign(
            &batten_fsio::disk::Disk,
            &link("named-exe", "/opt/bin/batten.exe"),
            &exe
        ));
        assert!(is_foreign(
            &batten_fsio::disk::Disk,
            &link("other", "/opt/bin/hk"),
            &exe
        ));
        std::fs::write(dir.join("file"), "#!/bin/sh\n").unwrap();
        assert!(is_foreign(
            &batten_fsio::disk::Disk,
            &dir.join("file"),
            &exe
        ));
        assert!(!is_foreign(
            &batten_fsio::disk::Disk,
            &dir.join("nothing"),
            &exe
        ));
    }

    /// Only a flat host's file gains `"version": 1`, and never over one the
    /// user set.
    #[test]
    fn only_a_flat_file_gains_a_version_and_never_over_its_own() {
        let mut nested = batten_facts::json::json!({});
        let _ = add_missing(
            &mut nested,
            claude(),
            &["Stop"],
            &hook::wiring_command(crate::config_model::Harness::ClaudeCode),
            crate::config_model::Harness::ClaudeCode,
        );
        assert!(nested.get("version").is_none(), "{nested}");
        let cursor = hook::WiringFile::Whole(".cursor/hooks.json");
        let command = hook::wiring_command(crate::config_model::Harness::Cursor);
        let mut flat = batten_facts::json::json!({});
        let _ = add_missing(
            &mut flat,
            cursor,
            &["stop"],
            &command,
            crate::config_model::Harness::Cursor,
        );
        assert_eq!(flat["version"], 1);
        let mut own = batten_facts::json::json!({"version": 2});
        let _ = add_missing(
            &mut own,
            cursor,
            &["stop"],
            &command,
            crate::config_model::Harness::Cursor,
        );
        assert_eq!(own["version"], 2);
    }

    /// A declared hook a foreign file holds is replaced wherever this checkout
    /// owns its hooks directory, `core.hooksPath` inside the work tree too; a
    /// declared runner that resolves is not owed, one that does not is.
    #[test]
    fn a_declared_hook_in_an_owned_hooks_path_is_replaced() {
        let dir = scratch("link-gate-hooks-path");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let config = dir.join(".git").join("config");
        let mut text = crate::fsio::stream::source_text(&config).unwrap();
        text.push_str("[core]\n\thooksPath = githooks\n");
        std::fs::write(&config, text).unwrap();
        std::fs::write(
            dir.join("batten.toml"),
            "version = 1\n\n[hook.git]\npre-commit = [\"sh\", \"-c\", \"true\"]\n\
             pre-push = [\"no-such-runner-anywhere\"]\n",
        )
        .unwrap();
        let hooks = dir.join("githooks");
        std::fs::create_dir_all(&hooks).unwrap();
        std::fs::write(hooks.join("pre-commit"), "#!/bin/sh\n").unwrap();
        let report = link_git_hooks(&crate::run_cache::ParseCache::off(), &dir, false).unwrap();
        assert!(report.foreign.is_empty(), "{report:?}");
        assert_eq!(report.runner_unresolved, vec!["pre-push".to_owned()]);
        assert_eq!(
            std::fs::read_link(hooks.join("pre-commit")).unwrap(),
            std::env::current_exe().unwrap()
        );
    }

    /// A surface that cannot be read is skipped, never taken for an empty one
    /// to write over; one that is absent is owed; one that is not an object
    /// gains nothing.
    #[test]
    fn an_unreadable_surface_is_skipped_and_an_absent_one_is_owed() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let repo = files.scratch("register-committed-unreadable");
        let surface = |file: hook::WiringFile| match file {
            hook::WiringFile::Key { path, .. } | hook::WiringFile::Whole(path) => path,
        };
        let owes_claude = |repo: &Path| {
            register_committed(&files, repo, true)
                .unwrap()
                .iter()
                .any(|(harness, _)| *harness == crate::config_model::Harness::ClaudeCode)
        };
        assert!(owes_claude(&repo), "an absent surface is owed");
        files
            .create_dir_all_at(repo.join(surface(claude())))
            .unwrap();
        assert!(!owes_claude(&repo), "a directory is not read as empty");
        files.remove_dir_all(&repo.join(surface(claude()))).unwrap();
        files
            .replace_at(repo.join(surface(claude())), "[]")
            .unwrap();
        assert!(!owes_claude(&repo), "an array gains nothing");
        assert!(
            !repo.exists(),
            "the surfaces live only in the run's filesystem"
        );
    }

    /// A symlink at `at` naming `target`; a no-op off unix, whose cases return
    /// before they reach one.
    fn symlink(target: &str, at: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, at).unwrap();
        #[cfg(not(unix))]
        let _ = (target, at);
    }
}
