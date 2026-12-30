//! The programs the project's pin puts on `PATH` (CLOUD-1028).
//!
//! # The defect this fact exists for
//!
//! Measured 2026-08-23: a session reproducing an in-gate failure ran
//! `./tests/bats/bin/bats --filter … tests/land.bats`. That invocation reaches
//! the same binary the declared task reaches, with the same argv — what it drops
//! is the pin's ENVIRONMENT, so `CI_REQUIRED_CHECKS` was unset and sixty runs
//! died on the unset variable rather than on the assertion under test. An
//! unset-variable death under `set -u` is indistinguishable from an assertion
//! failure at the resolution a caller reads, so the tool most likely to be
//! reached for when investigating a flaky gate is the one that manufactures a
//! fake one. Three false claims and one false Urgent row followed.
//!
//! # Why the set is resolved and not written down
//!
//! A `shape` row matches its program token by equality, so covering the defect
//! with rows means one literal per spelling — and the set is not a repository's
//! to state: every consuming project pins different programs, and the set moves
//! whenever the manifest or the lockfile does. So it is asked for.
//!
//! # What "the pin provides" means, measured rather than assumed
//!
//! **Not the install list.** A pin can report the directories of the tools it
//! INSTALLED — 62 program names on the checkout this was measured against, and
//! the runner from the incident above is not one of them, because it is a git
//! submodule the manifest puts on `PATH` rather than a tool the pin installs. A
//! fact built on the install list would have missed the exact invocation that
//! produced the incident.
//!
//! What the pin actually provides is the difference between the `PATH` it
//! composes and the one this process already has: 49 names here, `bats` among
//! them. Names in directories the ambient `PATH` already carries are excluded by
//! construction from the DIFFERENCE. The pin's own install directories are
//! added back (`bin_paths`, CLOUD-2904): a pin can select a program rather
//! than place it, and the Rust toolchain's directory is the rustup proxy
//! directory the ambient `PATH` already carries, so the difference alone
//! dropped `cargo`. The hook reads [`provided`], which falls back to the
//! install store itself, so the preset holds where no record was minted and
//! no cargo-only row is needed (CLOUD-2633).
//!
//! **Executable regular files only.** An install directory is often an extracted
//! archive root, so `LICENSE`, `README.md`, `docs/` and `man/` sit beside the
//! binary. Six of the 49 were that; a set carrying them would refuse
//! `README.md` as though it were a program.
//!
//! # Two costs, and the split is the whole design
//!
//! Resolving this runs a program, which is [`crate::facts::Cost::Effect`], and
//! an `Effect` fact may not be resolved on the mediated path — that is the fact
//! model's own statement, not a preference. So the answer is resolved ONCE, off
//! the hot path, and the mediated call reads what was recorded:
//!
//! * [`refresh`] asks the pin and records. It spawns.
//! * [`cached`] reads the record and never spawns, which is what makes the fact
//!   [`crate::facts::Cost::Read`] where a call is being adjudicated.
//!
//! # The key is what can invalidate the answer, and THE PIN NAMES IT
//!
//! The record is filed under a digest of the pin's own configuration files, so a
//! session that adds a tool changes one of them, the next read misses, and the
//! next refresh re-resolves. Keying on a timestamp instead would either re-spawn
//! on a clock nobody set or serve a stale set after an install, and both are
//! answers about the wrong thing.
//!
//! **Which files those are is asked, never written down.** Non-negotiable rule 1
//! forbids a consuming project's artifact names inside this crate, and
//! `no_artifact_name_reaches_the_core` is the gate that computes it — so a
//! `const` naming a manifest and a lockfile is unwritable here, and the obvious
//! escape (a `sources` list on the enabling row) is refused one layer down:
//! `rules.rs` denies `sources` on a `scope = "mediated_call"` row at LOAD,
//! because that column is what a tree row hands its bundle. Both refusals point
//! the same way. The pin already knows which files configure it, so [`configs`]
//! asks it, and the answer is recorded beside the set it keys.
//!
//! **Plus their siblings, re-read every time.** A pin's *lockfile* is not one of
//! the files it lists as configuration, and a lockfile moving without its
//! manifest — an install resolving a floating version — is exactly the change
//! this key exists to catch. So each reported config contributes every file
//! beside it sharing its name up to the first `.`, computed at READ time rather
//! than stored: a lockfile that appears after the record was written changes the
//! key, instead of being invisible until the next session.
//!
//! # Every failure is could-not-look, and could-not-look allows
//!
//! No pin, no checkout, a spawn that fails, a record under a different key, a
//! composed `PATH` that adds nothing: all [`Look::CouldNotLook`]. A gate that
//! refuses where it cannot see becomes the reason work cannot proceed, and this
//! one would refuse every program in the project.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::facts::Look;

/// The programs the pin provides, or could-not-look.
///
/// A named alias rather than a bare `Look<BTreeSet<String>>` for the reason
/// [`crate::hook::ReceiptFacts`] carries one: the three-valued answer is the
/// point, and a reader should see it named at every call site.
pub type PinnedFacts = Look<BTreeSet<String>>;

/// One run's repaired and re-resolved pin answers, by root and the pin's key
/// as it stood ([`memoised`]); held on the run's parse cache.
pub type Memo = std::collections::BTreeMap<(PathBuf, Option<String>), PinnedFacts>;

/// The store, beside `batten-receipts/` and deliberately not inside it.
///
/// `pub(crate)` for [`key`]'s reason: [`crate::taskset`] files a second record
/// beside this one, and two spellings of one directory is a second thing to
/// drift.
///
/// A receipt attests that a DECISION was taken and is keyed to the subject it
/// was taken about; this is a memoised reading of the world, keyed to what can
/// change it. Filing the second under the first's name would put a fact where
/// every reader expects a claim.
pub(crate) const STORE: &str = "batten-facts";

/// The record's name inside [`STORE`].
const RECORD: &str = "pinned-programs";

/// The mediator this fact asks. One name, matching [`crate::config_model::RequireVia`]'s
/// single variant — a second spelling of "which pin" is a second thing to drift.
pub(crate) const MEDIATOR: &str = "mise";

/// The argv that reaches `program` through the pin: the mediator, and the
/// arguments that must precede the program's own.
///
/// **One spelling, because two callers now compose it** (CLOUD-1324): the
/// engine's spawn ladder, and the analyser acquisition that must run under the
/// pin's environment rather than merely at its `PATH`. A second composition is a
/// second authority over an argv, which is the class
/// `rules/policy-modules.md` records for the mediated surface and which
/// holds here for the same reason.
#[must_use]
pub fn mediated(program: &str) -> (&'static str, Vec<String>) {
    (
        MEDIATOR,
        vec!["exec".to_owned(), "--".to_owned(), program.to_owned()],
    )
}

/// The record, as one writer writes it and one reader reads it.
///
/// A struct rather than a hand-rolled line format for the reason CLOUD-1093
/// measured one layer over: a fixture that spells the bytes itself passes while
/// the real writer and the real reader disagree. Serde owns both directions, so
/// there is one shape and no second parser.
#[derive(serde::Serialize, serde::Deserialize)]
struct Record {
    /// The digest of the pin's configuration at the moment the set was resolved.
    key: String,
    /// The files the pin named as configuring it, so the reader can recompute
    /// the key without asking the pin again.
    configs: Vec<PathBuf>,
    /// The answer.
    programs: BTreeSet<String>,
    /// The keyed files' stat identity when `key` was derived ([`stamped`]).
    /// Absent from a record written before CLOUD-2440, which is then believed
    /// only by its key.
    #[serde(default)]
    stamps: Stamps,
}

/// Each keyed path with its stat identity, an absent file as `None` — what a
/// record was keyed over, as `crate::cache::stamp` sees it (CLOUD-2440).
pub(crate) type Stamps = Vec<(PathBuf, Option<String>)>;

/// The stamps to record beside a key derived at `at`, taken BEFORE the key's
/// read — or none, where a file changed too close to `at` for a later change in
/// the same timestamp tick to show in its stamp (git's racy rule,
/// `crate::cache::Stamp::racily_clean`). A record with no stamps is believed
/// by its key alone.
pub(crate) fn stamped(
    files: &dyn crate::fsio::files::Files,
    configs: &[PathBuf],
    at: std::time::Duration,
) -> Stamps {
    // UNIX ONLY. Elsewhere a stamp carries no ctime (`crate::cache::stamp`), so
    // an in-place edit that keeps the length and restores the mtime — a
    // `touch -r`, a `cp -p`, a sync tool — would read as unchanged where the
    // byte hash this shortcut skips would catch it (code review of CLOUD-2440).
    // Off unix a record carries no stamps and is believed by its key, as before.
    if !cfg!(unix) {
        return Stamps::new();
    }
    let now: Vec<(PathBuf, Option<crate::cache::Stamp>)> = keyed_paths(files, configs)
        .into_iter()
        .map(|path| {
            let stamp = crate::cache::stamp(&path);
            (path, stamp)
        })
        .collect();
    let racy = now
        .iter()
        .any(|(_, stamp)| stamp.as_ref().is_some_and(|stamp| stamp.racily_clean(at)));
    if racy {
        return Stamps::new();
    }
    let stamps: Stamps = now
        .into_iter()
        .map(|(path, stamp)| (path, stamp.map(|stamp| stamp.fields)))
        .collect();
    if stamps.iter().any(|stamp| unstampable(files, stamp)) {
        return Stamps::new();
    }
    stamps
}

/// The key over `configs` and the stamps to record beside it, stamped before
/// the key's read and again after it. A keyed file that appeared, vanished or
/// changed while the key was read would leave stamps about a different set of
/// files than the key hashed, so stamps are recorded only where both passes
/// agree (code review of CLOUD-2440). Each pass is judged settled against
/// `clock`.
pub(crate) fn stamped_key(
    files: &dyn crate::fsio::files::Files,
    configs: &[PathBuf],
    clock: &batten_ambient::clock::Clock,
) -> Option<(String, Stamps)> {
    let before = stamped(files, configs, crate::cache::now(clock));
    let key = key(files, configs)?;
    let after = stamped(files, configs, crate::cache::now(clock));
    Some((key, settled(before, &after)))
}

/// `before`, where nothing moved between it and `after`; otherwise no stamps.
fn settled(before: Stamps, after: &Stamps) -> Stamps {
    if before == *after {
        before
    } else {
        Stamps::new()
    }
}

/// Whether a record keyed `key` over `configs`, with `stamps`, is about the
/// files as they stand (CLOUD-2440).
///
/// BY STAT IDENTITY FIRST: the hook believed two records a call by re-reading
/// and re-hashing the manifests whole, 2.07M of 43.2M instructions, though
/// nothing had changed. Recorded stamps that equal the files' stamps now prove
/// the same in a few `stat`s; anything else — no stamps, or any one moved — is
/// today's answer, the key recomputed from the bytes.
pub(crate) fn still_keyed(
    files: &dyn crate::fsio::files::Files,
    configs: &[PathBuf],
    key: &str,
    stamps: &Stamps,
) -> bool {
    // A record with no stamps is believed by its key alone, so it pays no stats.
    if !stamps.is_empty() {
        let current: Stamps = keyed_paths(files, configs)
            .into_iter()
            .map(|path| {
                let identity = crate::cache::stat_identity(&path);
                (path, identity)
            })
            .collect();
        // Over nothing present the key is `None`, which never matched a record:
        // stamps that say every file is absent must not answer where it refused.
        let any_present = current.iter().any(|(_, identity)| identity.is_some());
        let all_stamped = !current.iter().any(|stamp| unstampable(files, stamp));
        if current == *stamps && all_stamped && any_present {
            return true;
        }
    }
    self::key(files, configs).as_deref() == Some(key)
}

/// A file that is there but yields no stamp (a pre-epoch mtime): its stamp
/// reads as an absent file's, and as unchanged while it is edited, so neither
/// [`stamped`] nor [`still_keyed`] believes one. `exists` follows a link, as
/// `crate::cache::stamp` does, so a dangling one is absent to both.
fn unstampable(
    files: &dyn crate::fsio::files::Files,
    (path, identity): &(PathBuf, Option<String>),
) -> bool {
    identity.is_none() && files.exists(path)
}

/// Every file that decides the key, given the configs the pin reported.
///
/// Each reported path contributes itself and every file beside it whose name
/// agrees up to the first `.` — the lockfile beside the manifest, and any local
/// overlay beside both. Sorted and deduplicated, because a key that depended on
/// directory order would miss on a tree nothing changed.
pub(crate) fn keyed_paths(
    files: &dyn crate::fsio::files::Files,
    configs: &[PathBuf],
) -> BTreeSet<PathBuf> {
    let mut out: BTreeSet<PathBuf> = configs.iter().cloned().collect();
    for config in configs {
        let (Some(dir), Some(stem)) =
            (config.parent(), config.file_name().and_then(|n| n.to_str()))
        else {
            continue;
        };
        let prefix = stem.split('.').next().unwrap_or(stem);
        let Ok(entries) = files.read_dir_at(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.split('.').next() == Some(prefix) && files.is_file(&entry.path()) {
                out.insert(entry.path());
            }
        }
    }
    out
}

/// The digest the record is filed under, or `None` where nothing could be read.
///
/// `pub(crate)` because [`crate::taskset`] files its own record under the SAME
/// key (CLOUD-856): both are memoised readings of the toolchain manifest, so two
/// derivations would be two answers to "has the manifest moved" that can
/// disagree — and the one that says "no" wins by being read first.
///
/// An absent member contributes a stable token rather than voiding the key — a
/// project with a manifest and no lockfile is a real project. Every member
/// absent is a different answer, and is `None`: a key over nothing would file
/// every project's set under one name.
pub(crate) fn key(files: &dyn crate::fsio::files::Files, configs: &[PathBuf]) -> Option<String> {
    let mut owned: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
    let mut any = false;
    for path in keyed_paths(files, configs) {
        let path_bytes = path.to_string_lossy().into_owned().into_bytes();
        match files.source_bytes_at(&path) {
            Ok(bytes) => {
                any = true;
                owned.push((path_bytes, Some(bytes)));
            }
            // A DIRECTORY IS PRESENT BY ITS PATH (CLOUD-2904): an install's
            // version directory keys the record by being there, and one added
            // or removed moves the path set the key hashes.
            Err(_) if files.is_dir(&path) => {
                any = true;
                owned.push((path_bytes, Some(Vec::new())));
            }
            // An absent member contributes a stable token, so a lockfile that
            // appears LATER changes the key rather than being absorbed by it.
            Err(_) => owned.push((path_bytes, None)),
        }
    }
    // THE CRATE'S ONE FRAMING (CLOUD-2315), not a concatenation. This was
    // `path ‖ bytes ‖ path ‖ bytes` with no boundary, so moving bytes between a
    // path and its contents left the digest unchanged, and an absent member's
    // `-` token equalled a present file holding `-`. Each part is now its own
    // length-prefixed field, and presence is a field of its own.
    let mut fields: Vec<&[u8]> = Vec::with_capacity(3 * owned.len());
    for (path, bytes) in &owned {
        fields.push(path);
        match bytes {
            Some(bytes) => {
                fields.push(b"present");
                fields.push(bytes);
            }
            None => fields.push(b"absent"),
        }
    }
    any.then(|| crate::identity::cache_key(&fields).to_hex())
}

/// Where the record lives for `root`'s checkout.
fn record_path(env: &batten_ambient::host::HostEnv, root: &Path) -> Option<PathBuf> {
    crate::git::store_git_dir(env, root)
        .ok()
        .map(|dir| dir.join(STORE).join(RECORD))
}

/// The recorded answer, or could-not-look. Never spawns.
///
/// This is the reading the mediated path takes. A record whose key does not
/// match the pin's configuration as it stands NOW is not a stale answer to be
/// trusted a little — it is an answer about a different toolchain, and reading
/// it would be the fact model's own could-not-look-as-a-pass failure.
#[must_use]
pub fn cached(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> PinnedFacts {
    let Some(path) = record_path(env, root) else {
        return Look::CouldNotLook;
    };
    let Ok(text) = files.source_text_at(path) else {
        return Look::CouldNotLook;
    };
    let Ok(record) = batten_facts::json::from_str::<Record>(&text) else {
        return Look::CouldNotLook;
    };
    // Recomputed from the RECORDED configs rather than by asking the pin again,
    // which is what keeps this function free of the `Effect` its own doc says it
    // may not pay.
    if !still_keyed(files, &record.configs, &record.key, &record.stamps) {
        return Look::CouldNotLook;
    }
    // An EMPTY recorded set is could-not-look rather than "the pin provides
    // nothing". The only way a real pin adds no program is that the composed
    // PATH matched the ambient one, which `resolve` already refuses to call an
    // answer; a record that says otherwise is one this code did not write.
    if record.programs.is_empty() {
        Look::CouldNotLook
    } else {
        Look::Is(record.programs)
    }
}

/// Whether a record exists that can no longer answer (CLOUD-1324). Never spawns.
///
/// **The two could-not-looks have different remedies, and only one of them is a
/// fault.** A project with no pin at all has no record and nothing to repair;
/// a project whose record stopped validating has a real thing to fix, and until
/// it is fixed every pinned program reads as absent. [`cached`] correctly answers
/// could-not-look to both, which is right for a fact and useless for a diagnosis.
///
/// So the question is asked as a file read over the two things a reader can act
/// on: a record is THERE, and it does not answer. Measured — one of the pin's own
/// configuration files was edited mid-session and a record written the previous
/// day stopped validating, leaving `doctor` able to say only that some declared
/// program was missing. Which files those are is [`configs`]'s answer and never a
/// name here (non-negotiable rule 1).
///
/// A record that cannot be located at all is not stale: it is absent, which this
/// reports as `false` for the same reason the fact allows on could-not-look.
#[must_use]
pub fn record_is_stale(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    record_exists(files, env, root) && matches!(cached(files, env, root), Look::CouldNotLook)
}

// THE OBLIGATION IS BOUND HERE, AND THE SWEEP NOW APPLIES IT (CLOUD-1371, then
// CLOUD-1369).
//
// `obligations-bound` asks that a §7 obligation name a tracked file carrying its
// slug as a `#MUTANT` row, and this is that file: `record_is_stale` above is what
// CLOUD-1371 changed, so mutating it is what a case must catch.
//
// **This paragraph used to say the sweep could not reach it, and that is now
// false rather than merely stale.** It read: `mutate`'s source resolution offers
// "a task name, a module stem, or a preset name", with no arm for a Rust source,
// so the row was declared and never applied — named as a gap instead of hidden,
// which was the right call and is what made the gap findable. CLOUD-1369 landed
// the arm it named. The subject is `engine-pinned`, registered in
// `$MUTANT_GATES`, and a survivor here is a finding like any other.
//
// Worth keeping rather than deleting: this declaration is what proved the route
// on a predicate nobody wrote for it. The census reported it `uncovered` the
// moment the opener widened — a row declared, swept by nothing — which is the
// arm that would otherwise have read as coverage.

/// Whether a record is on disk at all, whatever it says (CLOUD-1371).
///
/// The half of [`record_is_stale`] that is about EXISTENCE, named so a caller
/// asking the other question — *is this tree missing a record it needs* — reads
/// the same file through the same helper rather than spelling the path a second
/// time. Never spawns and never parses: presence is all it claims.
#[must_use]
pub fn record_exists(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    record_path(env, root).is_some_and(|path| files.is_file(&path))
}

/// Ask the pin, record the answer, and return it. Spawns.
///
/// Called where an `Effect` is admissible — at session start, once — so that
/// every mediated call afterwards pays a file read. A failure to record is not a
/// failure to answer: the caller still gets the resolved set, and the next
/// session resolves again.
#[must_use]
pub fn refresh(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> PinnedFacts {
    let resolved = resolve(files, env, root);
    if let Look::Is(programs) = &resolved {
        // Discarded deliberately: a record that could not be written is not a
        // failure to answer. The caller still gets the resolved set, and the next
        // session resolves again — which is the same could-not-look the reader
        // already handles.
        let recorded = record(files, env, root, &configs(files, env, root), programs);
        // A RECORD THAT CANNOT BE REWRITTEN IS REMOVED, never left stale: it
        // already answers nothing, and a stale one reads as a lapse to repair
        // on every later spawn (CLOUD-2904, once `resolve` read the install
        // store and stopped failing where nothing could key a record).
        if !recorded && let Some(path) = record_path(env, root) {
            let _removed = files.remove_file_at(path);
        }
    }
    resolved
}

/// [`refresh`] whatever the record's state, at most once per root per process
/// (CLOUD-1371).
///
/// **The sibling below is the EAGER entry point and this is the LAZY one**, and
/// the difference is entirely in what the caller has already established. Asking
/// the pin costs two runner spawns, so who may ask, and when, is the whole design:
/// [`repaired`] is safe to call before a spawn because it first establishes there
/// is a stale record to fix, and this one is safe only AFTER a spawn has failed,
/// because by then the cost is bounded by how rarely that happens.
///
/// Both share the one memo, so a root that asks either way asks once.
#[must_use]
pub fn re_resolved(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    memo: &std::sync::Mutex<Memo>,
    root: &Path,
) -> PinnedFacts {
    memoised(files, env, memo, root, |root| refresh(files, env, root))
}

/// [`refresh`], at most once per root per process, and only where a record
/// EXISTS and has stopped answering (CLOUD-1324).
///
/// **The bound is not an optimisation.** `refresh` spawns the runner twice, and
/// `record` may be unable to write the answer down — no git directory, a
/// read-only tree — in which case [`cached`] still cannot answer on the next
/// call. An unbounded repair would then pay those two spawns for EVERY program
/// of EVERY rule. Measured as flakiness first: without it, one `enforce` over a
/// fixture became slow enough under a parallel suite to be indistinguishable
/// from a broken gate.
///
/// **Keyed by root rather than a bare once-cell**, which is the part a first
/// draft got wrong: one process judges many trees — every fixture in the suite,
/// and any tool driving several checkouts — so a single cached answer would hand
/// the second tree the first tree's toolchain. The map is small and lives for the
/// process, matching how long the answer is good for.
///
/// A poisoned lock answers could-not-look rather than panicking: this is a repair,
/// and a repair that kills the run is worse than one that declines.
#[must_use]
pub fn repaired(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    memo: &std::sync::Mutex<Memo>,
    root: &Path,
) -> PinnedFacts {
    // NO RECORD IS NOT A STALE ONE, and this narrowing is what keeps the EAGER
    // repair from being a spawn storm. `cached` answers could-not-look for two
    // very different trees: one whose record stopped validating, and one that
    // simply has none — a fresh clone, and EVERY FIXTURE REPOSITORY. Re-asking
    // the pin in the second case buys nothing HERE, because this is called
    // before a spawn is attempted and so pays on every program of every rule.
    //
    // Measured: without it, a full test binary paid two runner spawns per fixture
    // root — the per-root memo bounds a repeat, not the first ask, and a suite
    // creates hundreds of roots. Concurrent `git commit`s inside those fixtures
    // began failing under the load, at ~50x their isolated duration.
    //
    // **AND AN ABSENT RECORD IS STILL A FAULT — it is simply not THIS entry
    // point's to repair** (CLOUD-1371). The premise this narrowing rested on was
    // written here as "`refresh_pinned` writes the first record at session start",
    // which holds for a record never written and fails for one that STOPS
    // EXISTING mid-session: nothing re-created it, so every pinned program read
    // as absent for the rest of the session. That case is [`re_resolved`]'s, off
    // a spawn that has already failed, where the cost is bounded by rarity
    // instead of by this guard.
    if !(record_is_stale(files, env, root) || record_lapsed(files, env, root)) {
        return Look::CouldNotLook;
    }
    re_resolved(files, env, memo, root)
}

/// Whether this checkout's record is absent where session setup has already
/// filed facts beside it (CLOUD-2904): a mint that failed, not a tree that
/// never had one.
///
/// Measured 4 Dec: `batten-facts/` held `task-argv` and no `pinned-programs`,
/// so for the whole session `pin table other` refused nothing and a bare
/// `jq` ran 1.7 against the pin's 1.8.2. The [`repaired`] guard skips an
/// absent record because a fixture has none and asking there stormed the
/// suite; a fixture has no [`STORE`] directory either, so the store's
/// existence is what separates the two without a spawn.
fn record_lapsed(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    record_path(env, root)
        .is_some_and(|path| !files.exists(&path) && path.parent().is_some_and(Path::is_dir))
}

/// [`refresh`] behind the shared per-root memo.
///
/// **Keyed by root rather than a bare once-cell**, which is the part a first
/// draft got wrong: one process judges many trees — every fixture in the suite,
/// and any tool driving several checkouts — so a single cached answer would hand
/// the second tree the first tree's toolchain. The map is small and lives for the
/// process, matching how long the answer is good for.
///
/// A poisoned lock answers could-not-look rather than panicking: this is a repair,
/// and a repair that kills the run is worse than one that declines.
///
/// ONE MEMO FOR BOTH ENTRY POINTS, so a root that asks eagerly and then lazily —
/// or the reverse — still asks the pin once. Two memos would make the bound
/// depend on which door the caller came through.
///
/// KEYED BY THE PIN AS IT STANDS TOO (CLOUD-2904): by root alone, a pin edited
/// within one process (an in-process case rewriting `rust-toolchain.toml`, or
/// an install landing) was answered with the toolchain it named before. The
/// key is the one the on-disk record is checked against, [`key`] over
/// [`configs`], so the memo is never older than the record it stands in for.
///
/// HELD ON THE RUN (CLOUD-2904 AU30): `memo` is the run's
/// ([`crate::run_cache::ParseCache::memo`]), so two runs in one process —
/// two in-process cases, a lap and its hook — never answer from each other's
/// repair.
fn memoised(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    memo: &std::sync::Mutex<Memo>,
    root: &Path,
    ask: impl FnOnce(&Path) -> PinnedFacts,
) -> PinnedFacts {
    let at = (root.to_path_buf(), key(files, &configs(files, env, root)));
    if let Ok(seen) = memo.lock()
        && let Some(answer) = seen.get(&at)
    {
        return answer.clone();
    }
    let resolved = ask(root);
    // A RECORD THAT CANNOT BE REWRITTEN AND CANNOT ANSWER IS GARBAGE, and the
    // repair clears it rather than leaving `doctor` to report it forever.
    //
    // Measured: a container whose ambient `PATH` already carries the pin's shim
    // directory. `resolve` answers could-not-look there BY DESIGN — a program you
    // would have reached anyway is not one the pin supplies — so `refresh` writes
    // nothing, and a record written before that directory was on `PATH` stays on
    // disk keyed to a state that will never recur. `record_is_stale` then reports
    // a fault with no remedy, over a container where every declared program is in
    // fact reachable.
    //
    // Removing it is the honest repair and it costs nothing: the record is
    // engine bookkeeping under `$GIT_DIR`, keyed so a non-matching one is never
    // read, and the next resolvable state writes a fresh one.
    if matches!(resolved, Look::CouldNotLook)
        && let Some(path) = record_path(env, root)
    {
        // Discarded for `record`'s reason: a file that could not be removed is
        // not a failure to answer. The reading stays could-not-look either way.
        let _removed = files.remove_file_at(path);
    }
    if let Ok(mut seen) = memo.lock() {
        seen.insert(at, resolved.clone());
    }
    resolved
}

/// Write `programs` as `root`'s record, keyed to `configs` as they stand.
///
/// Public because the alternative is a test that hand-spells the record's
/// format: a fixture writing those bytes itself would pass while the real writer
/// and the real reader disagreed, which is the shape that let a whole suite pass
/// over a receipt no producer could write (CLOUD-1093). One writer, one reader,
/// and the test drives both.
///
/// Returns whether the record was written. A `false` is not an error the caller
/// must handle — the fact simply answers could-not-look next time — but it is the
/// difference between "recorded" and "resolved", and a caller asserting the first
/// should not have to infer it.
#[must_use]
pub fn record(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    configs: &[PathBuf],
    programs: &BTreeSet<String>,
) -> bool {
    // THE HOST'S CLOCK, never the run's: it judges whether file times the
    // kernel stamped have settled, and the kernel stamps by the host's.
    let clock = batten_ambient::clock::Clock::host();
    let (Some((key, stamps)), Some(path)) =
        (stamped_key(files, configs, &clock), record_path(env, root))
    else {
        return false;
    };
    let record = Record {
        key,
        configs: configs.to_vec(),
        programs: programs.clone(),
        stamps,
    };
    let Ok(body) = batten_facts::json::to_string(&record) else {
        return false;
    };
    if let Some(parent) = path.parent()
        && files.create_dir_all_at(parent).is_err()
    {
        return false;
    }
    files.replace_at(path, body).is_ok()
}

/// The paths that key the pin's record, READ, NEVER ASKED of the pin's runner
/// (CLOUD-2904): the checkout's toolchain pin, by its bytes, and each tool
/// version the install store holds, by its path. A changed channel, or an
/// install added or removed, moves the key; spawning the runner to list its
/// configuration stat'ed its whole install store. Nothing present is a real
/// answer, and keys no record.
#[must_use]
pub fn configs(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Vec<PathBuf> {
    let pin = root.join("rust-toolchain.toml");
    let mut paths: Vec<PathBuf> = files.is_file(&pin).then_some(pin).into_iter().collect();
    paths.extend(installed_versions(files, &install_store(env)));
    paths
}

/// Every `<tool>/<version>` directory under the install store `installs`,
/// sorted; empty where it cannot be read.
fn installed_versions(files: &dyn crate::fsio::files::Files, installs: &Path) -> Vec<PathBuf> {
    let mut versions: Vec<PathBuf> = directories_in(files, installs)
        .iter()
        .flat_map(|tool| directories_in(files, tool))
        .collect();
    versions.sort();
    versions
}

/// The directories directly under `dir`, sorted; none where it cannot be read.
fn directories_in(files: &dyn crate::fsio::files::Files, dir: &Path) -> Vec<PathBuf> {
    files
        .list(dir)
        .unwrap_or_default()
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| files.is_dir(path))
        .collect()
}

/// Whether this process stands OUTSIDE the toolchain the checkout at `root`
/// pins: its `rust-toolchain.toml` names a channel, and `RUSTUP_TOOLCHAIN`
/// here is unset or names another (CLOUD-2904).
///
/// THE TOOLCHAIN A STEP RUNS MUST NOT DEPEND ON HOW BATTEN WAS LAUNCHED. A pin
/// can select a program rather than place it: the Rust toolchain is chosen by
/// `RUSTUP_TOOLCHAIN` through rustup's proxy, which the ambient `PATH` already
/// carries, so a `batten` started outside the pin found `cargo` and `rustc`
/// there and ran rustup's default instead of the pinned release. The key's
/// `rustc -vV` probe and the compile then agreed with each other and not with
/// the pin, and a lap answered `lint:clippy:base` from a red compiled under
/// that default.
///
/// READ, NEVER ASKED: the pin file is read a line at a time. Asking the
/// mediator for its whole composed environment stat'ed 14,055 files of its
/// installs per process, and batten work is never routed through it; a
/// pinned variable other than the toolchain is no longer compared.
///
/// Asked every time. No pin answers `false`: could-not-look never reroutes a
/// spawn.
///
/// NEVER CACHED FOR THE PROCESS (CLOUD-2904): a memo keyed by root answered a
/// second in-process run with the first's verdict, though each run states its
/// own `RUSTUP_TOOLCHAIN` and a case may rewrite the pin. Both reads are a
/// line of one file and one variable.
#[must_use]
pub fn outside(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    outside_of(
        toolchain_pin(files, root).as_deref(),
        env.var("RUSTUP_TOOLCHAIN").as_deref(),
    )
}

/// Whether a process whose `RUSTUP_TOOLCHAIN` is `here` stands outside the
/// pinned channel `pinned`. Pure, so the decision is a case of its own.
fn outside_of(pinned: Option<&str>, here: Option<&str>) -> bool {
    pinned.is_some_and(|pinned| here != Some(pinned))
}

/// The channel the checkout at `root` pins, from its `rust-toolchain.toml`.
fn toolchain_pin(files: &dyn crate::fsio::files::Files, root: &Path) -> Option<String> {
    toolchain_channel(files, &root.join("rust-toolchain.toml"))
}

/// A runner and the arguments that precede the program's own.
pub type Route = (&'static str, Vec<String>);

/// The argv that runs `program` under the pinned toolchain from outside it:
/// rustup's own `run <channel>` (CLOUD-2904), never the pin's runner. `None`
/// for a program the toolchain does not select, or where no channel is pinned.
#[must_use]
pub fn routed(files: &dyn crate::fsio::files::Files, root: &Path, program: &str) -> Option<Route> {
    if !TOOLCHAIN_PROGRAMS.contains(&program) {
        return None;
    }
    let channel = toolchain_pin(files, root)?;
    Some((
        "rustup",
        vec!["run".to_owned(), channel, program.to_owned()],
    ))
}

/// The programs the pin provides, as a mediated call reads them (CLOUD-2633):
/// the minted record, else every program the mediator's install store holds.
///
/// THE STORE IS READ, NEVER ASKED, so this costs no spawn and has nothing to
/// lapse. Measured 4 Dec: the session-start mint failed, the record was never
/// written, and for the whole session `pin table other` refused nothing — a
/// bare `jq` ran 1.7 against the pin's 1.8.2. A program the mediator installed
/// is one it provides, whatever the record says; `cached` keeps its own
/// meaning, minted or not, for `doctor`.
#[must_use]
pub fn provided(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> PinnedFacts {
    match cached(files, env, root) {
        Look::CouldNotLook => {
            let installed = installed_programs(files, &installs_dir(env));
            if installed.is_empty() {
                Look::CouldNotLook
            } else {
                Look::Is(installed)
            }
        }
        known => known,
    }
}

/// The mediator's install store: `$MISE_DATA_DIR/installs`, else
/// `$XDG_DATA_HOME/mise/installs`, else `~/.local/share/mise/installs`.
fn installs_dir(env: &batten_ambient::host::HostEnv) -> PathBuf {
    install_store(env)
}

/// Where the pin's install store holds the program `name`: the first
/// executable of that name among its tools' directories, or `None`.
#[must_use]
pub fn installed_program(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    name: &str,
) -> Option<PathBuf> {
    install_dirs(files, &install_store(env))
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|path| executable(path))
}

/// The pin's install store, for a pointer naming where a pinned program lives.
#[must_use]
pub fn install_store(env: &batten_ambient::host::HostEnv) -> PathBuf {
    let var = |name: &str| env.var(name).filter(|value| !value.is_empty());
    var("MISE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| var("XDG_DATA_HOME").map(|data| PathBuf::from(data).join(MEDIATOR)))
        .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".local/share").join(MEDIATOR)))
        .unwrap_or_default()
        .join("installs")
}

/// Every executable an install store holds: under `<tool>/<version>/`, its
/// `bin/`, and one level of subdirectory with its own `bin/` — the depths the
/// store's archives extract to (`.mise-bins/`, `cargo-dist-<target>/`). A
/// version that is a link (Rust's is the rustup proxy directory) is followed.
fn installed_programs(files: &dyn crate::fsio::files::Files, installs: &Path) -> BTreeSet<String> {
    programs_in(files, &install_dirs(files, installs))
}

/// Every directory the install store keeps programs in: each tool version's
/// own directory and its `bin/`, one level of nesting deep.
fn install_dirs(files: &dyn crate::fsio::files::Files, installs: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for tool in directories_in(files, installs) {
        for version in directories_in(files, &tool) {
            dirs.push(version.join("bin"));
            for nested in directories_in(files, &version) {
                dirs.push(nested.join("bin"));
                dirs.push(nested);
            }
            dirs.push(version);
        }
    }
    dirs
}

/// Resolve the set by asking the mediator.
/// Resolve the set by READING the install store, never by asking the
/// mediator (CLOUD-2904): batten work is never routed through the pin's
/// runner. Asking it (`env --json`, `bin-paths`) stat'ed 14,055 files of its
/// installs per process. An empty store is could-not-look, as before.
fn resolve(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    _root: &Path,
) -> PinnedFacts {
    let programs = installed_programs(files, &installs_dir(env));
    if programs.is_empty() {
        Look::CouldNotLook
    } else {
        Look::Is(programs)
    }
}

/// The executable regular files in `dirs`, by name.
///
/// The executable bit is read as METADATA, never enforced: this process may well
/// be root, where a permission test decides nothing. What it distinguishes is a
/// program from the `LICENSE` and `README.md` an extracted archive leaves beside
/// one — six of the 49 names on this checkout.
fn programs_in(files: &dyn crate::fsio::files::Files, dirs: &[PathBuf]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for dir in dirs {
        let Ok(entries) = files.read_dir_at(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            // A symlink is followed rather than skipped: a shim directory is
            // links to real binaries, and reading the link as "not a file" would
            // empty the set on exactly the layout the pin most often produces.
            if kind == crate::fsio::files::Kind::Dir {
                continue;
            }
            if !executable(&entry.path()) {
                continue;
            }
            if let Some(name) = entry.file_name().to_str() {
                out.insert(name.to_owned());
            }
        }
    }
    out
}

/// Does any execute bit stand on this path?
///
/// Where the platform has no execute bit (Windows), a regular file on a `PATH`
/// directory is the closest honest reading, and the alternative — an extension
/// allowlist — is a second authority over what counts as a program.
fn executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| crate::git::executable_bit_or(&meta, meta.is_file()))
}

/// The programs a toolchain line may name: the rustup toolchain's own.
pub(crate) const TOOLCHAIN_PROGRAMS: [&str; 2] = ["rustc", "cargo"];

/// The channel the `rust-toolchain.toml` at `pin` names: `[toolchain]
/// channel`, read a line at a time and stopped at it, never the whole file
/// (`rules/rust.md` "Governing principles").
pub(crate) fn toolchain_channel(
    files: &dyn crate::fsio::files::Files,
    pin: &Path,
) -> Option<String> {
    use std::io::BufRead as _;
    let file = std::io::BufReader::new(files.open(pin).ok()?);
    let mut in_toolchain = false;
    for line in file.lines() {
        let line = line.ok()?;
        let line = line.trim();
        if line.starts_with('[') {
            in_toolchain = line == "[toolchain]";
            continue;
        }
        if in_toolchain && line.starts_with("channel") {
            let entry: toml::Table = line.parse().ok()?;
            return entry.get("channel")?.as_str().map(str::to_owned);
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// AU30: a repaired pin is one run's answer. Two runs in one process each
    /// own a parse cache, so the second run asks the toolchain afresh rather
    /// than reading the first run's memo, while one run never asks twice.
    #[test]
    fn a_runs_pin_memo_is_never_another_runs() {
        let root = Path::new("/memory/pinned-two-runs");
        let asked = std::cell::Cell::new(0_u32);
        let spy = |_: &Path| {
            asked.set(asked.get() + 1);
            Look::Is(BTreeSet::from(["cargo".to_owned()]))
        };
        let first = crate::run_cache::ParseCache::off();
        let second = crate::run_cache::ParseCache::off();

        let once = memoised(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            first.memo::<std::sync::Mutex<crate::pinned::Memo>>(),
            root,
            spy,
        );
        let again = memoised(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            first.memo::<std::sync::Mutex<crate::pinned::Memo>>(),
            root,
            spy,
        );
        assert_eq!(asked.get(), 1, "one run asks the toolchain once");
        assert_eq!(once, again, "and answers from its memo after");

        let other = memoised(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            second.memo::<std::sync::Mutex<crate::pinned::Memo>>(),
            root,
            spy,
        );
        assert_eq!(
            asked.get(),
            2,
            "another run never reads the first run's memo"
        );
        assert_eq!(other, once);
    }

    #[cfg(test)]
    /// CLOUD-2315: an absent member and a present member holding the absence
    /// token's bytes are two different keys. Unframed, both concatenated to the
    /// same material, so a record keyed over one answered for the other.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn an_absent_member_never_collides_with_a_present_one() {
        let memory = batten_fsio::memory::Memory::new();
        let dir = memory.scratch("pinned-key");
        memory.write_at(dir.join("a.cfg"), "A").expect("a");
        let configs = vec![dir.join("a.cfg"), dir.join("b.cfg")];
        let absent = key(&memory, &configs);
        memory.write_at(dir.join("b.cfg"), "-").expect("b");
        let present = key(&memory, &configs);
        assert!(
            absent.is_some() && present.is_some(),
            "one member present keys"
        );
        assert_ne!(absent, present, "absent and present-as-`-` are two answers");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A manifest in a scratch directory, and the moment well past its racy
    /// window that a record "written later" is stamped at.
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn manifest(name: &str) -> (PathBuf, Vec<PathBuf>, std::time::Duration) {
        let dir = crate::scratch::scratch(name);
        std::fs::write(dir.join("tools.toml"), "[tools]\n").expect("manifest");
        let configs = vec![dir.join("tools.toml")];
        let later = crate::cache::now(&batten_ambient::clock::Clock::host())
            + std::time::Duration::from_hours(1);
        (dir, configs, later)
    }

    /// CLOUD-2440: unchanged stamps believe the record without the hash — a key
    /// the bytes would refuse still answers, because nothing was read.
    #[test]
    fn a_record_whose_configs_are_unchanged_is_believed_without_reading() {
        let (dir, configs, later) = manifest("pinned-stamped-hit");
        let stamps = stamped(&batten_fsio::disk::Disk, &configs, later);
        // `cfg!`, not `#[cfg]`: the off-unix arm is what the windows leg runs,
        // and it is the only thing that sees the unix-only guard removed.
        if cfg!(unix) {
            assert!(!stamps.is_empty(), "the premise: stamps were recorded");
            assert!(
                still_keyed(&batten_fsio::disk::Disk, &configs, "not-the-key", &stamps),
                "unchanged stamps are believed without recomputing the key"
            );
        } else {
            assert!(
                stamps.is_empty(),
                "off unix a stamp has no ctime, so none is recorded"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An edit after the stamps were taken is a miss, so the key decides.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_config_edited_after_the_record_is_a_miss() {
        let (dir, configs, later) = manifest("pinned-stamped-edited");
        // Backdated, as the racy rule guarantees of any recorded file: on a
        // coarse-clock kernel an edit in the creation's tick would share its mtime.
        std::fs::File::options()
            .write(true)
            .open(&configs[0])
            .expect("manifest")
            .set_modified(batten_ambient::clock::real::wall() - std::time::Duration::from_secs(10))
            .expect("backdated mtime");
        let stamps = stamped(&batten_fsio::disk::Disk, &configs, later);
        if cfg!(unix) {
            assert!(!stamps.is_empty(), "the premise: stamps were recorded");
        }
        // The same length, so only the times tell the edit apart.
        std::fs::write(&configs[0], "[tasks]\n").expect("edit");
        assert!(
            !still_keyed(&batten_fsio::disk::Disk, &configs, "not-the-key", &stamps),
            "an edited manifest falls through to the key, which refuses"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stamps taken within a timestamp tick of the files' last change are not
    /// recorded: a second change in that tick would not show in them.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be stamped is a broken test"
    )]
    fn a_record_stamped_in_its_racy_window_is_hashed() {
        let (dir, configs, _) = manifest("pinned-stamped-racy");
        // The file's own change time, not the clock, so a slow runner stays racy.
        let at = crate::cache::stamp(&configs[0]).expect("stamp").changed;
        let stamps = stamped(&batten_fsio::disk::Disk, &configs, at);
        assert!(
            !still_keyed(&batten_fsio::disk::Disk, &configs, "not-the-key", &stamps),
            "racy stamps are not recorded, so the key decides"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that is there but has no stamp — a pre-epoch mtime — is not
    /// recorded as absent: no stamps are recorded, so the key decides.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_present_file_without_a_stamp_records_no_stamps() {
        let (dir, configs, later) = manifest("pinned-stamped-unstampable");
        std::fs::File::options()
            .write(true)
            .open(&configs[0])
            .expect("manifest")
            .set_modified(std::time::UNIX_EPOCH - std::time::Duration::from_secs(1))
            .expect("pre-epoch mtime");
        assert!(
            crate::cache::stamp(&configs[0]).is_none(),
            "the premise: the file yields no stamp"
        );
        assert!(
            stamped(&batten_fsio::disk::Disk, &configs, later).is_empty(),
            "an unstampable present file withholds every stamp"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sibling that appeared while the key was read leaves the two stamp
    /// passes disagreeing, and neither is recorded.
    #[test]
    fn stamps_that_moved_around_the_read_are_not_recorded() {
        let lock = PathBuf::from("/x/tools.lock");
        let before: Stamps = vec![(lock.clone(), None)];
        let after: Stamps = vec![(lock.clone(), Some("stat:1".to_owned()))];
        assert!(settled(before.clone(), &after).is_empty(), "moved: none");
        assert_eq!(settled(before.clone(), &before), before, "settled: kept");
    }

    /// Stamps over configs that are all absent — recorded in a window where the
    /// manifest was briefly gone — answer nothing: the key over nothing is
    /// `None`, which refuses every record.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_record_over_only_absent_configs_is_a_miss() {
        let (dir, configs, later) = manifest("pinned-stamped-all-absent");
        std::fs::remove_file(&configs[0]).expect("remove");
        let stamps = stamped(&batten_fsio::disk::Disk, &configs, later);
        if cfg!(unix) {
            assert_eq!(stamps, vec![(configs[0].clone(), None)], "the premise");
        }
        assert!(
            !still_keyed(&batten_fsio::disk::Disk, &configs, "not-the-key", &stamps),
            "nothing present is never a hit"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A config recorded absent that comes back with no stamp reads exactly as
    /// it was recorded; it is still a miss, so the key decides.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_config_reappearing_without_a_stamp_is_a_miss() {
        let (dir, mut configs, later) = manifest("pinned-stamped-reappearing");
        // A second config, absent when stamped; the first stays present, so it is
        // not the nothing-present rule that refuses.
        let overlay = dir.join("overlay.toml");
        configs.push(overlay.clone());
        let stamps = stamped(&batten_fsio::disk::Disk, &configs, later);
        if cfg!(unix) {
            assert!(
                stamps.contains(&(overlay.clone(), None)),
                "the premise: the overlay was recorded absent"
            );
        }
        std::fs::write(&overlay, "[tools]\n").expect("overlay");
        std::fs::File::options()
            .write(true)
            .open(&overlay)
            .expect("manifest")
            .set_modified(std::time::UNIX_EPOCH - std::time::Duration::from_secs(1))
            .expect("pre-epoch mtime");
        assert!(
            crate::cache::stamp(&overlay).is_none(),
            "the premise: the overlay yields no stamp"
        );
        assert!(
            !still_keyed(&batten_fsio::disk::Disk, &configs, "not-the-key", &stamps),
            "a present file without a stamp is not the absent one recorded"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_is_reached_through_the_mediators_exec() {
        assert_eq!(
            mediated("tool"),
            (
                "mise",
                vec!["exec".to_owned(), "--".to_owned(), "tool".to_owned()]
            )
        );
    }

    /// A config keys itself and the FILES beside it sharing its stem, never a
    /// directory of that stem and never an unrelated file.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_config_keys_the_files_sharing_its_stem_and_nothing_else() {
        let dir = crate::scratch::scratch("pinned-keyed-paths");
        for file in ["tool.toml", "tool.lock", "other.txt"] {
            std::fs::write(dir.join(file), file).expect("file");
        }
        std::fs::create_dir_all(dir.join("tool.d")).expect("dir");
        assert_eq!(
            keyed_paths(&batten_fsio::disk::Disk, &[dir.join("tool.toml")]),
            BTreeSet::from([dir.join("tool.lock"), dir.join("tool.toml")])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only an executable regular file is a program: not the README an archive
    /// leaves beside one, and not a directory.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn only_an_executable_file_is_a_program() {
        let dir = crate::scratch::scratch("pinned-programs-in");
        // A copy keeps its source's mode, so copying a small system executable
        // needs no platform's permission API. Off unix every regular file is a
        // program, so any bytes will do.
        if cfg!(unix) {
            std::fs::copy("/bin/sh", dir.join("tool")).expect("copy");
        } else {
            std::fs::write(dir.join("tool"), "x").expect("tool");
        }
        std::fs::write(dir.join("README"), "read me").expect("readme");
        std::fs::create_dir_all(dir.join("sub")).expect("dir");
        let expected: BTreeSet<String> = if cfg!(unix) {
            BTreeSet::from(["tool".to_owned()])
        } else {
            BTreeSet::from(["README".to_owned(), "tool".to_owned()])
        };
        assert_eq!(
            programs_in(&batten_fsio::disk::Disk, std::slice::from_ref(&dir)),
            expected
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The eager repair repairs a stale record: afterwards it is gone or fresh,
    /// never still stale.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_stale_record_does_not_survive_its_repair() {
        let root = crate::scratch::scratch("pinned-repaired");
        crate::gitwrite::init_on_main(&root).expect("init");
        let config = root.join("pin.toml");
        std::fs::write(&config, "before").expect("config");
        assert!(record(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            std::slice::from_ref(&config),
            &BTreeSet::from(["tool".to_owned()])
        ));
        std::fs::write(&config, "after").expect("config");
        assert!(
            record_is_stale(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root
            ),
            "the premise: the record is stale"
        );
        let _ = repaired(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            &std::sync::Mutex::default(),
            &root,
        );
        assert!(!record_is_stale(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// THE RECORD IS FOUND UNDER THE RUN'S CEILING (27 Dec, CLOUD-2904).
    ///
    /// Fails by: `record_path` discovering the repository under the process's
    /// environment instead of the one it is handed — a run fencing its walk
    /// with `GIT_CEILING_DIRECTORIES` then reads another repository's record.
    #[test]
    fn the_record_is_found_under_the_runs_ceiling() {
        let top = crate::scratch::scratch("pinned-record-ceiling");
        crate::gitwrite::init_on_main(&top).expect("init");
        let nested = top.join("a").join("b");
        std::fs::create_dir_all(&nested).expect("nested");
        let open = batten_ambient::host::HostEnv::default();
        let fenced = open
            .clone()
            .set("GIT_CEILING_DIRECTORIES", top.join("a").to_string_lossy());
        assert!(
            record_path(&open, &nested).is_some(),
            "the premise: unfenced, the walk finds the repository"
        );
        assert!(
            record_path(&fenced, &nested).is_none(),
            "under the run's ceiling the walk stops short of the repository"
        );
        let _ = std::fs::remove_dir_all(&top);
    }

    /// An absent record beside other filed facts is a lapsed mint, and one
    /// with no store at all is a tree that never had one (CLOUD-2904).
    ///
    /// Fails by: the lapse unread (the gate off for a whole session after one
    /// failed mint), or a fixture with no store read as lapsed (the spawn storm
    /// the narrowing exists to prevent).
    #[test]
    fn an_absent_record_beside_filed_facts_is_lapsed() {
        let root = crate::scratch::scratch("pinned-lapsed");
        crate::gitwrite::init_on_main(&root).expect("init");
        assert!(
            !record_lapsed(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root
            ),
            "no store: a fixture, not a lapse"
        );
        let store = record_path(&batten_ambient::host::HostEnv::default(), &root)
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .expect("the store");
        std::fs::create_dir_all(&store).expect("store");
        std::fs::write(store.join("task-argv"), "").expect("a sibling fact");
        assert!(
            record_lapsed(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root
            ),
            "a store with no record: a failed mint"
        );
        std::fs::write(store.join(RECORD), "").expect("the record");
        assert!(
            !record_lapsed(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root
            ),
            "a record on disk is not lapsed"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every program the install store holds is provided, at the depths its
    /// archives extract to, through a linked version (CLOUD-2633).
    ///
    /// Fails by: a linked version unread (Rust's toolchain, the one pinned
    /// program also on the ambient `PATH`, dropping out again), a nested
    /// archive's binary missed, or a non-executable named as a program.
    #[test]
    fn the_install_store_names_every_program_it_holds() {
        let root = crate::scratch::scratch("pinned-installs");
        let installs = root.join("installs");
        let exe = |path: &Path| {
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            std::fs::write(path, "").expect("file");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
                    .expect("mode");
            }
        };
        exe(&installs.join("aqua-jqlang-jq/1.8.2/jq"));
        exe(&installs.join("aqua-x-cov/0.9.2/.mise-bins/cargo-llvm-cov"));
        exe(&installs.join("node/22.0.0/bin/node"));
        exe(&root.join("cargo-home/bin/cargo"));
        std::fs::write(installs.join("node/22.0.0/LICENSE"), "").expect("license");
        std::fs::create_dir_all(installs.join("rust")).expect("rust");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("cargo-home/bin"), installs.join("rust/1.100.1"))
            .expect("link");
        let names = installed_programs(&batten_fsio::disk::Disk, &installs);
        for name in ["jq", "cargo-llvm-cov", "node", "cargo"] {
            assert!(names.contains(name), "{name} missing from {names:?}");
        }
        assert!(!names.contains("LICENSE"), "a non-executable is no program");
        assert!(installed_programs(&batten_fsio::disk::Disk, &root.join("absent")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The record is keyed by what the module reads, never by asking the
    /// pin's runner (CLOUD-2904): the checkout's toolchain pin and each tool
    /// version in the install store, so a new channel or an install added or
    /// removed moves the key.
    ///
    /// Fails by: the key's paths taken from the runner (neither the pin nor
    /// the versions listed), a version added leaving the key where it was, or
    /// directories alone keying nothing.
    #[test]
    fn the_record_is_keyed_by_the_pin_and_the_installed_versions() {
        let root = crate::scratch::scratch("pinned-configs");
        std::fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"9.9.9\"\n",
        )
        .expect("pin");
        let installs = root.join("installs");
        std::fs::create_dir_all(installs.join("jq").join("1.7")).expect("an install");
        assert_eq!(
            installed_versions(&batten_fsio::disk::Disk, &installs),
            [installs.join("jq").join("1.7")]
        );
        let paths = |installs: &Path| {
            let mut paths = vec![root.join("rust-toolchain.toml")];
            paths.extend(installed_versions(&batten_fsio::disk::Disk, installs));
            paths
        };
        let before =
            key(&batten_fsio::disk::Disk, &paths(&installs)).expect("the pin and an install key");
        std::fs::create_dir_all(installs.join("jq").join("1.8")).expect("another install");
        let after = key(&batten_fsio::disk::Disk, &paths(&installs)).expect("still keyed");
        assert_ne!(before, after, "an install added moves the key");
        assert!(
            key(
                &batten_fsio::disk::Disk,
                &installed_versions(&batten_fsio::disk::Disk, &installs)
            )
            .is_some(),
            "installs alone, with no pin file, still key a record"
        );
        assert!(
            configs(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default().sealed(),
                &root
            )
            .contains(&root.join("rust-toolchain.toml")),
            "the checkout's pin keys the record"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// THE TOOLCHAIN DEFECT, KEPT COVERED (CLOUD-2904): a process whose
    /// `RUSTUP_TOOLCHAIN` is unset or names another release stands outside a
    /// pinned channel, so its `cargo` runs under the pin, never rustup's
    /// default; a matching one, or no pin, stands inside.
    ///
    /// Fails by: an unset variable read as inside (rustup's default compiles
    /// the step), a match read as outside (every spawn rerouted), or a tree
    /// with no pin rerouted at all.
    #[test]
    fn a_process_outside_the_pinned_channel_is_outside() {
        assert_eq!(
            [
                outside_of(Some("1.100.1"), None),
                outside_of(Some("1.100.1"), Some("stable")),
                outside_of(Some("1.100.1"), Some("1.100.1")),
                outside_of(None, None),
            ],
            [true, true, false, false]
        );
    }

    /// Two runs in one process over the same root, each stating its own
    /// `RUSTUP_TOOLCHAIN`, each get their own verdict (CLOUD-2904).
    ///
    /// Fails by: a per-process memo answering the second run with the first's.
    #[test]
    fn each_run_is_judged_against_its_own_toolchain() {
        use batten_ambient::host::HostEnv;
        let memory = batten_fsio::memory::Memory::new();
        let dir = memory.scratch("pinned-outside-per-run");
        memory
            .write_at(
                dir.join("rust-toolchain.toml"),
                "[toolchain]\nchannel = \"1.100.1\"\n",
            )
            .expect("write the pin");
        // THE TOOLCHAIN IS THE ONE THE ENVIRONMENT HANDED IN NAMES (AU30).
        let under = |toolchain: &str| {
            outside(
                &memory,
                &HostEnv::default()
                    .sealed()
                    .set("RUSTUP_TOOLCHAIN", toolchain),
                &dir,
            )
        };
        assert!(!under("1.100.1"), "the pinned channel is inside");
        assert!(under("stable"), "another channel, asked second, is outside");
    }

    /// The pin's answer is asked again once the pin itself changes within the
    /// process, and not before (CLOUD-2904).
    ///
    /// Fails by: a memo keyed by root alone answering the edited pin with the
    /// toolchain it named before.
    #[test]
    fn an_edited_pin_is_asked_again() {
        let memory = batten_fsio::memory::Memory::new();
        let dir = memory.scratch("pinned-memo-edited");
        let pin = |channel: &str| {
            memory
                .write_at(
                    dir.join("rust-toolchain.toml"),
                    format!("[toolchain]\nchannel = \"{channel}\"\n"),
                )
                .expect("write the pin");
        };
        let memo = std::sync::Mutex::default();
        let answered = |name: &str| {
            memoised(
                &memory,
                &batten_ambient::host::HostEnv::default().sealed(),
                &memo,
                &dir,
                |_| Look::Is(BTreeSet::from([name.to_owned()])),
            )
        };
        pin("1.100.0");
        assert_eq!(
            answered("first"),
            answered("unasked"),
            "an unchanged pin is asked once"
        );
        pin("1.100.1");
        assert_eq!(
            answered("second"),
            Look::Is(BTreeSet::from([String::from("second")]))
        );
    }

    /// A toolchain program runs under the pinned channel by rustup's own
    /// `run`, read from the checkout's pin and never asked of the runner
    /// (CLOUD-2904); any other program, or a tree with no pin, has no route.
    ///
    /// Fails by: the route naming the pin's runner, another channel than the
    /// pin's, or rerouting a program the toolchain does not select.
    #[test]
    fn a_toolchain_program_is_routed_by_rustup_to_the_pinned_channel() {
        let root = std::env::temp_dir().join(format!("pinned-routed-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("root");
        assert_eq!(
            routed(&batten_fsio::disk::Disk, &root, "cargo"),
            None,
            "no pin, no route"
        );
        std::fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"9.9.9\"\n",
        )
        .expect("pin");
        let words = |program: &str| {
            routed(&batten_fsio::disk::Disk, &root, program)
                .map(|(runner, argv)| (runner.to_owned(), argv))
        };
        assert_eq!(
            [words("cargo"), words("rustc"), words("sh")],
            [
                Some((
                    String::from("rustup"),
                    vec![
                        String::from("run"),
                        String::from("9.9.9"),
                        String::from("cargo")
                    ]
                )),
                Some((
                    String::from("rustup"),
                    vec![
                        String::from("run"),
                        String::from("9.9.9"),
                        String::from("rustc")
                    ]
                )),
                None,
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
