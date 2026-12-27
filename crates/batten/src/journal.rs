//! The findings store's durable plumbing: append shards, a merged log with
//! `(generation, seqno)` cursors, and the store-format version (CLOUD-78).
//!
//! [`crate::store`] answers *which* store; [`crate::findings`] answers *what is
//! in it*. This answers **how it is written and read back safely** when several
//! worktrees and several processes touch it at once.
//!
//! # Shards append, merge folds, and the shards are the authority
//!
//! Every writer appends to **its own shard** (`journal/shards/<id>.jsonl`), so
//! the concurrent path has no shared mutable file and needs no lock at all.
//! Folding shards into the merged log is the only single-writer step, and it
//! takes an **OS advisory lock** — `flock`/`LockFileEx` via std `File::try_lock`, never a bare
//! lockfile. That distinction is load-bearing rather than stylistic: an advisory
//! lock is released by the kernel when the process dies, and this repository's
//! ambient ~2-minute foreground kill would otherwise strand a lockfile and brick
//! the store for every worktree, permanently, from one unlucky timeout.
//!
//! A writer that cannot take the lock is [`Merge::Busy`]. It is **not** an
//! error and must never become a deny: losing a race against another honest
//! session says nothing about the mediated call, and the entry is already
//! durable in the writer's own shard, so the next merge picks it up. The house
//! exit table stays total over `0/1/2/3` (non-negotiable rule 5) — busy is a
//! distinct *outcome*, mapped to allow at the boundary, never a fifth exit code.
//!
//! # Persist before emit
//!
//! [`append`] fsyncs before returning, so an entry an agent has been shown is
//! already on disk. The reverse order loses exactly the findings a crash makes
//! most interesting.
//!
//! # Cursors, and why a stale one resyncs rather than guesses
//!
//! A drain cursor is `(generation, seqno)`. GC does not rewrite history in
//! place, it **starts a new generation**, which invalidates every outstanding
//! cursor by construction. A cursor from another generation — or one pointing
//! past the end of this one — cannot be turned into a delta by any amount of
//! arithmetic, so [`since`] answers [`Drain::FullResync`] and hands back the
//! whole live set. Guessing a delta there would silently drop findings.
//!
//! # Versioning: no implicit upgrades
//!
//! The store records which record version it is written in. A binary **writes
//! the store's version, not its own** (`write-old`), and reads any version in
//! its supported window (`read-both`). Upgrading is only ever
//! `batten state migrate`. A binary meeting a store newer than it can write
//! enters [`Access::DegradedReadOnly`]: dedupe still works, emissions are marked
//! `persisted:false`, and the mapping is allow-with-warning — never deny, because
//! an out-of-date binary is an operator problem and refusing the agent's work is
//! not how it gets fixed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::findings::{
    Disposition, FINDINGS_SCHEMA, FINDINGS_SCHEMA_MIN, FindingRecord, Observation, Presentation,
};
use crate::identity::Fingerprint;

/// The journal layout's own version, independent of the record schema.
pub const JOURNAL_SCHEMA: u32 = 1;

/// The journal subtree under a bound store.
const JOURNAL_DIR: &str = "journal";
/// One append-only file per writer.
const SHARDS_DIR: &str = "shards";
/// The merged log cursors index into.
const MERGED_FILE: &str = "merged.jsonl";
/// The format record: which record version this store is written in, and where
/// the merged log has got to.
const FORMAT_FILE: &str = "format.json";
/// The file the shard-merge advisory lock is taken on.
const LOCK_FILE: &str = "merge.lock";
/// Entries already read from their shard whose record did not exist yet
/// (CLOUD-2820): retried on every merge until the record appears.
const PENDING_FILE: &str = "pending.jsonl";

/// The journal directory under a bound store.
fn journal_dir(store_dir: &Path) -> PathBuf {
    store_dir.join(JOURNAL_DIR)
}

/// The directory holding one append file per writer.
fn shards_dir(store_dir: &Path) -> PathBuf {
    journal_dir(store_dir).join(SHARDS_DIR)
}

/// Where a store records the version it is written in and its merge position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    /// The journal layout version ([`JOURNAL_SCHEMA`]).
    pub schema: u32,
    /// The record version this store is **written** in. Never assumed to equal
    /// [`FINDINGS_SCHEMA`]: that is the whole point of explicit migration.
    #[serde(rename = "findingsSchema")]
    pub findings_schema: u32,
    /// The current generation. Changes on GC, invalidating every cursor.
    pub generation: String,
    /// How many entries the merged log holds in this generation.
    pub seqno: u64,
    /// How many bytes of each shard (by file name) the merge has folded
    /// (CLOUD-2820). A merge folds only what lies past these marks, so an entry
    /// is applied exactly once and a reopen it preceded stands. Absent in a
    /// format written before the marks existed, which reads as "nothing
    /// folded" and takes the full replay once.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folded: BTreeMap<String, u64>,
}

impl Format {
    /// The format a store is created with: this binary's record version, a fresh
    /// generation, an empty log.
    fn fresh(store_dir: &Path) -> Self {
        Format {
            schema: JOURNAL_SCHEMA,
            findings_schema: FINDINGS_SCHEMA,
            generation: mint_generation(store_dir, 0),
            seqno: 0,
            folded: BTreeMap::new(),
        }
    }

    /// Whether this binary can write records in the store's version.
    ///
    /// Older is fine — write-old is the rolling window. Newer is not: writing a
    /// version whose fields this binary cannot represent would drop them.
    #[must_use]
    pub const fn is_writable(&self) -> bool {
        self.schema <= JOURNAL_SCHEMA
            && self.findings_schema <= FINDINGS_SCHEMA
            && self.findings_schema >= FINDINGS_SCHEMA_MIN
    }
}

/// A generation id: a fingerprint over the store path and a clock reading.
///
/// Irreproducible on purpose — a generation must never collide with a previous
/// one, or a stale cursor would be accepted as current and skip the resync it
/// exists to force. ENTROPY, NOT TIME, so it is the host's clock and never the
/// run's.
fn mint_generation(store_dir: &Path, bump: u64) -> String {
    let now = batten_ambient::clock::Clock::host()
        .wall()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let seed = format!(
        "{}:{now}:{}:{bump}",
        store_dir.display(),
        std::process::id()
    );
    crate::identity::store_fingerprint(&[&seed]).to_hex()
}

/// How a binary may use this store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// The store's version is one this binary can write.
    Writable(Format),
    /// The store is newer than this binary can write. Reads still work.
    DegradedReadOnly {
        /// The format as read, so a caller can report the two versions.
        format: Format,
        /// A pointer-only reason, safe to print.
        reason: String,
    },
}

impl Access {
    /// The format, whichever access this is.
    #[must_use]
    pub const fn format(&self) -> &Format {
        match self {
            Access::Writable(format) | Access::DegradedReadOnly { format, .. } => format,
        }
    }

    /// Whether writes may be persisted. Drives the `persisted` field on every
    /// emission, so a degraded run is visible to whoever reads the output rather
    /// than looking like a successful record.
    #[must_use]
    pub const fn is_writable(&self) -> bool {
        matches!(self, Access::Writable(_))
    }
}

/// The format file's path.
fn format_path(store_dir: &Path) -> PathBuf {
    journal_dir(store_dir).join(FORMAT_FILE)
}

/// Read the store's format, creating a fresh one if this store has none.
///
/// A store predating the journal has no format file; it is written in the oldest
/// record version by definition, and saying so is what lets `state migrate` have
/// something to upgrade *from*.
///
/// # Errors
///
/// Returns an error when the journal directory cannot be created or written.
pub fn open(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Result<Access> {
    let path = format_path(store_dir);
    // PARSED AS IT ARRIVES (CLOUD-3134), never read whole first.
    let format = match cache.files().open(&path) {
        Ok(stream) => batten_facts::json::from_reader::<_, Format>(std::io::BufReader::new(stream))
            .with_context(|| format!("read the store format {}", path.display()))?,
        Err(_) if legacy_records_exist(cache, store_dir) => Format {
            schema: JOURNAL_SCHEMA,
            findings_schema: FINDINGS_SCHEMA_MIN,
            generation: mint_generation(store_dir, 0),
            seqno: 0,
            folded: BTreeMap::new(),
        },
        Err(_) => {
            let fresh = Format::fresh(store_dir);
            write_format(cache, store_dir, &fresh)?;
            fresh
        }
    };
    if format.is_writable() {
        return Ok(Access::Writable(format));
    }
    let reason = format!(
        "store format {}/{} is newer than this binary writes ({}/{}); run `batten state migrate` with a newer batten",
        format.schema, format.findings_schema, JOURNAL_SCHEMA, FINDINGS_SCHEMA
    );
    Ok(Access::DegradedReadOnly { format, reason })
}

/// Whether this store already holds records written before the journal existed.
fn legacy_records_exist(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> bool {
    crate::findings::any(cache, store_dir)
}

/// Write the format record atomically.
fn write_format(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    format: &Format,
) -> Result<()> {
    let files = cache.files();
    let dir = journal_dir(store_dir);
    files
        .create_dir_all(&dir)
        .with_context(|| format!("create the journal directory {}", dir.display()))?;
    let json = batten_facts::json::to_string_pretty(format)?;
    let temp = dir.join(format!("{FORMAT_FILE}.{}.tmp", std::process::id()));
    files
        .replace(&temp, format!("{json}\n").as_bytes())
        .with_context(|| format!("write the store format {}", temp.display()))?;
    files
        .rename(&temp, &format_path(store_dir))
        .with_context(|| format!("publish the store format in {}", dir.display()))?;
    Ok(())
}

/// One journalled observation of a disposition.
///
/// Pointer-only by construction: a fingerprint, a rule id, a ref name, the two
/// enum axes and an occurrence count. No matched content reaches this file,
/// because the store never holds any.
///
/// # It became an EVALUATION record, and the two added fields are why (CLOUD-529)
///
/// Until the enforce surface journalled, the only writer was [`crate::drain`],
/// so every entry was a statement about *presentation* and the log was a set of
/// them. That set cannot answer "how often did this identity change state", which
/// is what an emission policy needs (CLOUD-165): the log carried no context to
/// separate two refs by and no observation to compare between entries, so
/// interleaved scans of two worktrees were indistinguishable from one identity
/// oscillating.
///
/// Both fields are `Option` with a `serde` default, which is the store's
/// write-old/read-both rule applied at the field level rather than the schema
/// one: an entry written by a binary that predates them reads back as "did not
/// say", and a reader must treat that as unknown rather than as a default ref or
/// a count of zero — the same fail-closed reading [`Observation::NotObserved`]
/// exists to force one level up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The identity this entry is about, as hex.
    pub identity: String,
    /// The rule that produced it — the key the FP rate aggregates by.
    pub rule: String,
    /// Which surface wrote it.
    ///
    /// Skipped when it is the default, so a drain entry is byte-identical to what a
    /// binary predating [`Origin`] wrote — a mixed fleet folding the same shard does
    /// not rewrite the log into a shape its siblings read differently.
    #[serde(default, skip_serializing_if = "Origin::is_drain")]
    pub origin: Origin,
    /// The ref this evaluation belongs to, when the writer knew one.
    ///
    /// A ref name, never a worktree path — [`crate::findings::Context`]'s law,
    /// restated here because this is the coordinate that keeps two worktrees at
    /// two refs from folding into one history. `None` is a writer that did not
    /// say, never a default ref.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// What the scan saw, when this entry records an evaluation.
    ///
    /// **Never applied to the record by [`merge`].** Occurrence state has exactly
    /// one writer, [`crate::findings::record`], and a second write path for the
    /// same field would be a second authority on it. This field exists so the
    /// emission plane can read an ordered per-(identity × context) history off
    /// the log it already keeps, rather than keeping a second one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<Observation>,
    /// What the agent did, if it has settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<Disposition>,
    /// Whether it reached the agent through the drain.
    ///
    /// Authoritative only from [`Origin::Drain`] — see that arm.
    pub presentation: Presentation,
    /// When [`append`] wrote this entry: nanoseconds since the Unix epoch.
    ///
    /// # The merged log had no order, and a reader was already assuming one
    ///
    /// [`crate::emission::assess`] scopes an identity's emission budget by
    /// POSITION in the merged log — an emission counts when its index is at or
    /// above the window's first evaluation. That reading is sound only if the log
    /// is chronological, and until this field existed it was not:
    /// [`read_shards`] concatenates whole shards in path-sort order, so the log
    /// was grouped by WRITER, and which writer came first was decided by whether
    /// a checkout's path fingerprint sorted above the drain shard's constant
    /// name. On the losing draw every emission sat below the window, the count
    /// was always zero, and flap suppression silently never fired — for that
    /// checkout, permanently, while the engine reported a working drain
    /// (CLOUD-1252, measured at 1 store in 13).
    ///
    /// NANOSECONDS, NOT THE MILLISECONDS THE ROW PROPOSED, and the resolution is
    /// the whole correctness of the tie-break rather than precision for its own
    /// sake. Ordering falls back to shard order for entries that compare equal,
    /// so any tie restores exactly the defect this field removes — and the
    /// evaluations a flap window is computed over are a handful of spawns inside
    /// one second, which is where millisecond ties live. One clock read either
    /// way.
    ///
    /// `Option` with a `serde` default, which is the store's write-old/read-both
    /// rule applied at the field level exactly as `context` and `observation`
    /// above apply it: an entry written by a binary predating this field reads
    /// back as "did not say". `None` sorts FIRST, so those entries keep their
    /// shard order ahead of every stamped one rather than being guessed a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

/// Which surface journalled an entry.
///
/// The log has two writers now, and they make different kinds of claim. Naming
/// the writer is what lets one rule read the emission channel and another read
/// the evaluation history off one file, instead of each inferring the writer from
/// which optional fields happen to be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    /// The advisory drain: a statement about **the emission channel** — this
    /// identity reached the agent, or the engine withheld it and why.
    ///
    /// The default, and that is not arbitrary: every entry written before
    /// [`Origin`] existed was a drain's, so an absent field reads back as the
    /// truth about those bytes rather than as a guess.
    #[default]
    Drain,
    /// A rule scan on the enforce surface (CLOUD-529): a statement about **an
    /// evaluation** — this identity was looked for at this ref, and this is what
    /// was seen.
    ///
    /// [`merge`] does **not** take `presentation` from one of these. Every
    /// [`crate::findings::NotShown`] arm is a reason the engine withheld a finding
    /// from the *drain*, so a scan surface has no standing to write that field; a
    /// scan that overwrote it would erase the drain's own suppression record and
    /// silently move the false-positive denominator [`crate::findings::effective_fp_rates`]
    /// computes.
    Scan,
    /// An agent answering a finding (CLOUD-587): a statement about **a
    /// disposition** — this identity was surfaced and here is what was decided.
    ///
    /// Distinct from [`Origin::Scan`] because the two make different claims and a
    /// reader auditing why a finding is settled should not have to infer which.
    /// They fold identically — [`merge`] applies `disposition` from any origin
    /// and `presentation` from [`Origin::Drain`] alone — so this variant costs
    /// the fold nothing and buys the record its provenance.
    ///
    /// **The mixed-fleet cost, stated because [`Origin`]'s own doc raises it.** A
    /// binary predating this variant cannot deserialize an entry carrying it, so
    /// it skips that shard line and does not fold the disposition. That is the
    /// same cost [`Origin::Scan`] paid when CLOUD-529 added it, and it fails in
    /// the safe direction: an unread settle leaves the finding unsettled, where
    /// spelling it `Scan` to stay readable would have made the record lie about
    /// who decided.
    Settle,
}

impl Origin {
    /// Whether this is the default arm, for the serialization skip above.
    #[must_use]
    pub const fn is_drain(&self) -> bool {
        matches!(self, Origin::Drain)
    }
}

/// Append `entry` to this writer's shard, fsynced before returning.
///
/// Persist-before-emit: the caller may emit only after this returns. Appending
/// needs no lock — a shard has exactly one writer — which is what keeps the
/// concurrent path free of contention entirely.
///
/// # Errors
///
/// Returns an error when the shard cannot be created, written, or synced.
pub fn append(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    shard: &str,
    entry: &Entry,
) -> Result<()> {
    // STAMPED HERE, WHICH IS THE ONE PLACE THAT KNOWS WHEN (CLOUD-1252). Every
    // caller constructs its entry as a statement about a finding, and none of
    // them is the authority on the log's order; stamping at the append means no
    // caller can forget, and `read_shards` gets a chronology instead of a
    // filename comparison. See [`Entry::at`] for what that comparison decided.
    //
    // A stamp the caller already set is KEPT rather than overwritten: a replay of
    // recorded bytes must land the time the original append saw, or a re-merge
    // would reorder history into the order it was replayed in.
    let stamped = match entry.at {
        Some(_) => entry.clone(),
        None => Entry {
            at: Some(now_nanos(&cache.clock())),
            ..entry.clone()
        },
    };
    append_line(
        cache,
        store_dir,
        shard,
        &batten_facts::json::to_string(&stamped)?,
    )
}

/// Nanoseconds since the Unix epoch, saturating at `u64::MAX`.
///
/// A clock that will not answer reads as `0`, which sorts with the unstamped
/// entries — the honest position for a writer that could not say when, and the
/// same fail-to-the-front reading [`Entry::at`] gives a binary that predates the
/// field. It is never an error: a journal append must not fail because the clock
/// did.
///
/// Read from the run's `clock`, which a case pins, so the case can hold this
/// conversion to the reading (CLOUD-2509, AU30).
fn now_nanos(clock: &batten_ambient::clock::Clock) -> u64 {
    u64::try_from(crate::cache::now(clock).as_nanos()).unwrap_or(u64::MAX)
}

/// Append one already-encoded line to a shard, durably.
///
/// **The one append path in this crate, and [`append`] is now a caller of it
/// rather than a second copy** (CLOUD-1713). Three shell programs hand-rolled a
/// durable append-only store under `.git/` while this machinery sat here with no
/// door — `reclaim-census` being a single-shard journal with a boot id as the
/// shard key, written by hand next to this file. Generalising the line write is
/// what opens the door without minting a second store, which is exactly what that
/// row forbids.
///
/// Persist-before-emit, and the `sync_all` is the half that makes the
/// discriminating case decidable: without it a caller can emit having written a
/// record the next boot cannot read. `reclaim-census` reached for `sync -d` for
/// this reason; the durability barrier moves here so no caller has to remember.
///
/// No lock, for [`append`]'s reason: a shard has exactly one writer.
///
/// # Errors
///
/// Returns an error when the shard cannot be created, written, or synced.
pub fn append_line(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    shard: &str,
    line: &str,
) -> Result<()> {
    let files = cache.files();
    let dir = shards_dir(store_dir);
    files
        .create_dir_all(&dir)
        .with_context(|| format!("create the shard directory {}", dir.display()))?;
    let path = dir.join(format!("{shard}.jsonl"));
    files
        .append(&path, line)
        .with_context(|| format!("append to the shard {}", path.display()))
}

/// [`append_line`] for a shard with ONE SEQUENTIAL writer, dropping a torn tail
/// first (CLOUD-843, round-2 review).
///
/// [`fold_lines`] drops a torn final fragment, but only until the next append:
/// `O_APPEND` writes the new record straight after the fragment and the two fold
/// back as one whole line. [`crate::durable::append_whole_lines`] truncates to the
/// last newline before writing, so what the fold discards is gone from disk too.
/// NOT [`append_line`] itself, whose shards take concurrent hook processes: the
/// truncate and the write are two operations, and a writer landing between them
/// would lose its record.
///
/// # Errors
///
/// Returns an error when the shard cannot be created, read, truncated, written,
/// or synced.
pub fn append_line_healing(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    shard: &str,
    line: &str,
) -> Result<()> {
    let files = cache.files();
    let dir = shards_dir(store_dir);
    files
        .create_dir_all(&dir)
        .with_context(|| format!("create the shard directory {}", dir.display()))?;
    let path = dir.join(format!("{shard}.jsonl"));
    files
        .append_whole_lines(&path, line)
        .with_context(|| format!("append to the shard {}", path.display()))
}

/// What folding every shard of a generic journal found.
///
/// **`task::Reading`'s three answers, and that type is the stated precedent
/// rather than a coincidence** (CLOUD-1713 §7). A fold over zero records is
/// *nothing* — a real answer — and is never the same claim as being unable to
/// read the store. Collapsing them is the dead-gate shape this whole crate is
/// written against: an unreadable store reported as "no records" reads clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fold {
    /// No shard holds a whole record. Nothing has been appended, or every line
    /// present was torn. A real answer.
    Nothing,
    /// Every whole record, shard-sorted then in append order.
    Records(Vec<String>),
    /// The store is there and cannot be read. Could-not-look.
    Unreadable(PathBuf),
}

/// Fold every shard of a generic journal into its whole records.
///
/// **A HALF-WRITTEN APPEND IS NOT A RECORD**, which is the discriminating case
/// (CLOUD-1032). A line counts only if it was terminated: the file's final
/// fragment is dropped unless the file ends in a newline, because a process that
/// died mid-`write` leaves exactly that. [`read_shards`] drops a torn trailing
/// line by failing to parse it as an [`Entry`]; a generic record has no schema to
/// fail against, so the termination has to be read off the bytes instead.
///
/// Shard order is lexical, for [`read_shards`]'s reason: a fold must be a pure
/// function of the shard contents and never of `read_dir` order (§6).
///
/// # Errors
///
/// Never returns an error: an unreadable store is [`Fold::Unreadable`], which is
/// an answer rather than a fault, and a caller that pattern-matches only
/// [`Fold::Records`] gets a compile error rather than a silent empty list.
#[must_use]
pub fn fold_lines(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Fold {
    let files = cache.files();
    let dir = shards_dir(store_dir);
    let names = match files.list(&dir) {
        Ok(names) => names,
        // ABSENT IS NOTHING, not unreadable: a store nobody has appended to has
        // no directory, and that is a genuine "no records" rather than a failure
        // to look. A store that exists and cannot be listed is the other arm.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Fold::Nothing,
        Err(_) => return Fold::Unreadable(dir),
    };
    // Sorted by the listing: names under one directory sort as their paths do.
    let paths: Vec<PathBuf> = names
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();

    let mut all = Vec::new();
    for path in paths {
        // Only terminated lines: a torn final record is a crash mid-append, never
        // a record, and `lines()` yields it like a whole one. Folded as they
        // arrive (CLOUD-3134), never read whole.
        let folded = files.open(&path).and_then(|stream| {
            crate::fsio::stream::fold_terminated_lines_of(stream, (), |(), line| {
                if !line.is_empty() {
                    all.push(line.to_owned());
                }
                std::ops::ControlFlow::Continue(())
            })
        });
        if folded.is_err() {
            return Fold::Unreadable(path);
        }
    }
    if all.is_empty() {
        Fold::Nothing
    } else {
        Fold::Records(all)
    }
}

/// The shard id for this process in this worktree.
///
/// Per **worktree**, not per process: a shard per process would mint a file per
/// invocation and never collect them.
#[must_use]
pub fn shard_id(worktree: &Path) -> String {
    crate::identity::store_fingerprint(&[&worktree.display().to_string()]).to_hex()
}

/// What a merge did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Merge {
    /// The merge ran. Carries the format as it now stands.
    Merged {
        /// The post-merge format, with the advanced `seqno`.
        format: Format,
        /// How many entries were folded in this round.
        applied: usize,
    },
    /// Another process holds the merge lock.
    ///
    /// Never an error and never a deny: the entries are already durable in their
    /// shards and the next merge folds them.
    Busy,
}

/// Read every shard's entries, in a deterministic order.
fn read_shards(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Result<Vec<Entry>> {
    let files = cache.files();
    let dir = shards_dir(store_dir);
    let Ok(names) = files.list(&dir) else {
        return Ok(Vec::new());
    };
    // Sorted by shard path, as the listing is, so a merge is a pure function of
    // the shard contents, never of directory order (§6 byte-stability).
    let paths: Vec<PathBuf> = names
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();

    let mut all = Vec::new();
    for path in paths {
        // A torn trailing line is dropped rather than failing the merge: the
        // writer will re-append it, and refusing to merge every other shard over
        // one partial write would make a crash contagious. Folded as it arrives
        // (CLOUD-3134).
        files
            .open(&path)
            .and_then(|stream| {
                crate::fsio::stream::fold_lines_of(stream, (), |(), line| {
                    if let Ok(entry) = batten_facts::json::from_str::<Entry>(line) {
                        all.push(entry);
                    }
                    std::ops::ControlFlow::Continue(())
                })
            })
            .with_context(|| format!("read the shard {}", path.display()))?;
    }
    // CHRONOLOGICAL, NOT ALPHABETICAL, and the sort is what makes the position
    // `emission::assess` reads mean what it reads it as (CLOUD-1252). Path order
    // groups the log by writer, so whether evaluations preceded presentations was
    // decided by a filename hash and flap suppression stopped firing entirely for
    // any checkout that drew the losing side.
    //
    // STABLE, and `None` first: `Option<u64>` orders `None` below every `Some`,
    // so entries from a binary predating the stamp keep their shard order ahead
    // of stamped ones — write-old/read-both, applied to the ordering rather than
    // only to the parse. A stable sort is also what keeps two entries sharing a
    // stamp in shard order rather than in an order the sort invented.
    //
    // The merge stays a pure function of shard CONTENTS — the stamp is a field in
    // those bytes — so §6 byte-stability holds and the sort is not a second
    // authority on anything: path order still decides ties, and now decides only
    // ties.
    all.sort_by_key(|entry| entry.at);
    Ok(all)
}

/// Fold every shard into the records and the merged log, under an advisory lock.
///
/// Idempotent by the merge rule: replaying the same shards applies the same
/// disposition join and lands the same records, so a merge that raced and lost
/// costs nothing but a repeat.
///
/// # Errors
///
/// Returns an error when the lock file, a shard, a record, or the format cannot
/// be read or written.
pub fn merge(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Result<Merge> {
    let dir = journal_dir(store_dir);
    cache
        .files()
        .create_dir_all(&dir)
        .with_context(|| format!("create the journal directory {}", dir.display()))?;
    let lock_path = dir.join(LOCK_FILE);
    // try_lock, never a blocking lock: a caller on the hook path has a latency
    // budget, and waiting on another session's merge would spend it on work that
    // session is already doing. Another holder is the busy *outcome*; a genuine
    // I/O error on the lock file is still an error, because that is Batten
    // failing rather than another session winning.
    let Some(lock) = cache
        .files()
        .try_lock(&lock_path)
        .with_context(|| format!("take the merge lock {}", lock_path.display()))?
    else {
        return Ok(Merge::Busy);
    };

    let mut format = match open(cache, store_dir)? {
        Access::Writable(format) => format,
        Access::DegradedReadOnly { format, .. } => {
            // A degraded binary reads and dedupes but must not advance the log.
            drop(lock);
            return Ok(Merge::Merged { format, applied: 0 });
        }
    };

    // INCREMENTAL, NOT A REPLAY (CLOUD-2820). Every merge used to fold every
    // entry in the log's history: on this repository's store that was 791
    // record reads and a 2.1 MB rewrite of the merged log on every `stop`, with
    // no shard grown. Worse, re-applying a folded disposition re-settled a
    // finding a key loss had reopened (CLOUD-529's one bypass of the join).
    // Each shard's folded byte count is kept in the format; a merge folds only
    // what lies past it, plus the entries still pending a record.
    //
    // THE FULL REPLAY STAYS FOR WHAT THE MARKS CANNOT VOUCH FOR: a shard shorter
    // than its mark (truncated or replaced) or a marked shard that is gone. A
    // shard only grows by append, so anything else is a change the marks do not
    // describe, and the replay is the answer that needs no history.
    let shards = shard_sizes(cache, store_dir);
    let grown_only = shards
        .iter()
        .all(|(name, len)| format.folded.get(name).is_none_or(|mark| mark <= len))
        && format.folded.keys().all(|name| shards.contains_key(name));
    if !grown_only || format.folded.is_empty() && format.seqno > 0 {
        return replay(cache, store_dir, lock, format, &shards);
    }

    let (fresh, marks) = read_past_marks(cache, store_dir, &format.folded, &shards)?;
    let pending = read_pending(cache, store_dir);
    let resolvable = pending.iter().any(|entry| {
        Fingerprint::from_hex(&entry.identity)
            .is_ok_and(|fingerprint| crate::findings::is_recorded(cache, store_dir, fingerprint))
    });
    if fresh.is_empty() && !resolvable {
        // Nothing new and nothing newly foldable: no record is read, and the
        // merged log is not rewritten.
        drop(lock);
        return Ok(Merge::Merged { format, applied: 0 });
    }

    let mut todo = pending;
    todo.extend(fresh.iter().cloned());
    let (applied, still_pending) = fold(cache, store_dir, &todo)?;
    if !fresh.is_empty() {
        // The merged log stays the stable `at`-sort of every entry: what it held
        // is already sorted, and the new entries join it in that order.
        let mut all = read_merged(cache, store_dir);
        all.extend(fresh);
        all.sort_by_key(|entry| entry.at);
        write_merged(cache, store_dir, &all)?;
        format.seqno = all.len() as u64;
    }
    write_pending(cache, store_dir, &still_pending)?;
    format.folded = marks;
    write_format(cache, store_dir, &format)?;
    // Explicit: the lock is released here, after the format is published, so a
    // racing merger never reads a log and a format that disagree.
    drop(lock);
    Ok(Merge::Merged { format, applied })
}

/// The full replay: every shard folded onto the records and the merged log
/// rewritten, then every shard marked as folded. What a store with no marks
/// takes once, and what [`merge`] falls back to when a shard did not only grow.
fn replay(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    lock: crate::fsio::files::Held,
    mut format: Format,
    shards: &BTreeMap<String, u64>,
) -> Result<Merge> {
    let entries = read_shards(cache, store_dir)?;
    let (applied, pending) = fold(cache, store_dir, &entries)?;
    write_merged(cache, store_dir, &entries)?;
    write_pending(cache, store_dir, &pending)?;
    format.seqno = entries.len() as u64;
    format.folded = shards.clone();
    write_format(cache, store_dir, &format)?;
    drop(lock);
    Ok(Merge::Merged { format, applied })
}

/// Fold `entries` onto their records, in order, writing each changed record
/// once. Returns how many entries were applied and the entries whose record
/// does not exist yet, which stay pending.
fn fold(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    entries: &[Entry],
) -> Result<(usize, Vec<Entry>)> {
    let mut applied = 0;
    let mut pending = Vec::new();
    // FOLDED IN MEMORY, WRITTEN ONCE PER RECORD. Writing the record once per
    // ENTRY cost two fsync+rename pairs per entry — 354k of each for 229 records
    // on this repository's own store, over 400s for one `enforce`. The fold is
    // the same sequential fold per identity (entry order is kept within each
    // record), so the landed records are byte-identical; only the number of
    // intermediate writes changes. A record the fold leaves unchanged is not
    // rewritten at all.
    let mut folded: BTreeMap<Fingerprint, (FindingRecord, FindingRecord)> = BTreeMap::new();
    for entry in entries {
        let Ok(fingerprint) = Fingerprint::from_hex(&entry.identity) else {
            continue;
        };
        let record = match folded.entry(fingerprint) {
            std::collections::btree_map::Entry::Occupied(held) => &mut held.into_mut().1,
            std::collections::btree_map::Entry::Vacant(slot) => {
                let Some(loaded) = crate::findings::load_one(cache, store_dir, fingerprint)? else {
                    // An entry for an identity with no record is not an error: the
                    // record may be GC'd, or the scan that mints it may not have run
                    // here yet. Dropping the entry would lose a disposition, so it
                    // stays pending and is folded when the record appears.
                    pending.push(entry.clone());
                    continue;
                };
                &mut slot.insert((loaded.clone(), loaded)).1
            }
        };
        record.merge_disposition(entry.disposition);
        // Presentation comes from the drain and nowhere else (see [`Origin::Scan`]),
        // and `observation` is applied by no writer here at all: occurrence state
        // belongs to `findings::record`, and folding it in a second time from the
        // log would be a second authority on one field.
        if entry.origin == Origin::Drain {
            record.presentation = entry.presentation;
        }
        applied += 1;
    }
    for (loaded, record) in folded.values() {
        if record != loaded {
            crate::findings::save_one(cache, store_dir, record)?;
        }
    }
    Ok((applied, pending))
}

/// Every shard's file name and length, sorted by name.
fn shard_sizes(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> BTreeMap<String, u64> {
    let files = cache.files();
    let dir = shards_dir(store_dir);
    let Ok(names) = files.list(&dir) else {
        return BTreeMap::new();
    };
    names
        .into_iter()
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext == "jsonl")
        })
        .filter_map(|name| {
            let len = files.meta(&dir.join(&name)).ok()?.len;
            Some((name, len))
        })
        .collect()
}

/// The entries past each shard's mark, sorted by stamp, and the new marks.
///
/// Only whole lines are read: a torn tail stays behind the new mark and is read
/// once its writer finishes it, exactly as [`read_shards`] drops it today.
fn read_past_marks(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    marks: &BTreeMap<String, u64>,
    shards: &BTreeMap<String, u64>,
) -> Result<(Vec<Entry>, BTreeMap<String, u64>)> {
    let mut fresh = Vec::new();
    let mut moved = BTreeMap::new();
    for (name, len) in shards {
        let from = marks.get(name).copied().unwrap_or(0);
        if from >= *len {
            moved.insert(name.clone(), from);
            continue;
        }
        let path = shards_dir(store_dir).join(name);
        let mut bytes = Vec::new();
        cache
            .files()
            .open(&path)
            .and_then(|mut stream| std::io::Read::read_to_end(&mut stream, &mut bytes))
            .with_context(|| format!("read the shard {}", path.display()))?;
        let start = usize::try_from(from).unwrap_or(usize::MAX).min(bytes.len());
        let tail = &bytes[start..];
        let whole = tail
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        fresh.extend(
            String::from_utf8_lossy(&tail[..whole])
                .lines()
                .filter_map(|line| batten_facts::json::from_str::<Entry>(line).ok()),
        );
        moved.insert(name.clone(), from + whole as u64);
    }
    fresh.sort_by_key(|entry| entry.at);
    Ok((fresh, moved))
}

/// The pending entries' path.
fn pending_path(store_dir: &Path) -> PathBuf {
    journal_dir(store_dir).join(PENDING_FILE)
}

/// The entries still waiting for their record; absent or unreadable is none.
fn read_pending(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Vec<Entry> {
    entries_of(cache, &pending_path(store_dir))
}

/// Every entry a JSON-lines file holds, folded as it arrives (CLOUD-3134); a
/// line that does not parse, a torn tail included, is no entry, and an
/// unreadable file holds none.
fn entries_of(cache: &crate::run_cache::ParseCache, path: &Path) -> Vec<Entry> {
    cache
        .files()
        .open(path)
        .and_then(|stream| {
            crate::fsio::stream::fold_lines_of(stream, Vec::new(), |mut held, line| {
                if let Ok(entry) = batten_facts::json::from_str::<Entry>(line) {
                    held.push(entry);
                }
                std::ops::ControlFlow::Continue(held)
            })
        })
        .unwrap_or_default()
}

/// Publish the pending entries, removing the file when there are none.
fn write_pending(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    pending: &[Entry],
) -> Result<()> {
    let files = cache.files();
    let path = pending_path(store_dir);
    if pending.is_empty() {
        return match files.remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(anyhow::Error::from(err))
                .with_context(|| format!("remove the pending entries {}", path.display())),
            _ => Ok(()),
        };
    }
    let mut body = String::new();
    for entry in pending {
        body.push_str(&batten_facts::json::to_string(entry)?);
        body.push('\n');
    }
    let temp = journal_dir(store_dir).join(format!("{PENDING_FILE}.{}.tmp", std::process::id()));
    files
        .replace(&temp, body.as_bytes())
        .with_context(|| format!("write the pending entries {}", temp.display()))?;
    files
        .rename(&temp, &path)
        .with_context(|| format!("publish the pending entries {}", path.display()))?;
    Ok(())
}

/// The merged log's path.
fn merged_path(store_dir: &Path) -> PathBuf {
    journal_dir(store_dir).join(MERGED_FILE)
}

/// Rewrite the merged log for this generation.
fn write_merged(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    entries: &[Entry],
) -> Result<()> {
    let dir = journal_dir(store_dir);
    let temp = dir.join(format!("{MERGED_FILE}.{}.tmp", std::process::id()));
    let mut body = String::new();
    for entry in entries {
        body.push_str(&batten_facts::json::to_string(entry)?);
        body.push('\n');
    }
    let files = cache.files();
    files
        .replace(&temp, body.as_bytes())
        .with_context(|| format!("write the merged log {}", temp.display()))?;
    files
        .rename(&temp, &merged_path(store_dir))
        .with_context(|| format!("publish the merged log in {}", dir.display()))?;
    Ok(())
}

/// A drain position: which generation, and how far into it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    /// The generation this cursor was issued in.
    pub generation: String,
    /// How many entries of that generation the holder has seen.
    pub seqno: u64,
}

/// What a drain gets back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drain {
    /// The cursor was current: here is what has happened since.
    Delta {
        /// The entries after the cursor's position.
        entries: Vec<Entry>,
        /// Where the holder now is.
        cursor: Cursor,
    },
    /// The cursor cannot be honoured — wrong generation, or past the end. Here
    /// is the whole live set and a fresh cursor.
    FullResync {
        /// Every entry in the current generation.
        entries: Vec<Entry>,
        /// The cursor to hold from now on.
        cursor: Cursor,
        /// Why the resync happened, as a pointer-only reason.
        reason: String,
    },
}

impl Drain {
    /// The cursor to hold next, whichever answer this is.
    #[must_use]
    pub const fn cursor(&self) -> &Cursor {
        match self {
            Drain::Delta { cursor, .. } | Drain::FullResync { cursor, .. } => cursor,
        }
    }

    /// The entries to act on, whichever answer this is.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        match self {
            Drain::Delta { entries, .. } | Drain::FullResync { entries, .. } => entries,
        }
    }
}

/// Read the merged log's current contents.
///
/// Infallible by construction: an absent log is an empty one (the ordinary
/// first-drain case), and an unparseable line is skipped the same way a torn
/// shard line is. There is no failure a caller could act on differently.
fn read_merged(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Vec<Entry> {
    entries_of(cache, &merged_path(store_dir))
}

/// The whole merged log, for a reader that holds no cursor and wants none.
///
/// [`since`] is the cursor-holding read: it answers a *delta* and issues the
/// position to hold next. A policy computing a ratio over a window of the history
/// needs the history rather than the delta, and asking for it through `since`
/// would mint a cursor nobody holds and report a resync nobody asked for. Same
/// bytes, no position — which is what keeps the emission policy a pure function
/// of the log (CLOUD-165) instead of a second holder of drain state.
#[must_use]
pub fn all(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Vec<Entry> {
    read_merged(cache, store_dir)
}

/// Everything after `cursor`, or a full resync when it cannot be honoured.
///
/// `None` is a first drain, which is a resync by definition — a holder with no
/// cursor has seen nothing and must be told everything.
///
/// # Errors
///
/// Returns an error when the format or the merged log cannot be read.
pub fn since(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    cursor: Option<&Cursor>,
) -> Result<Drain> {
    let format = open(cache, store_dir)?.format().clone();
    let entries = read_merged(cache, store_dir);
    let current = Cursor {
        generation: format.generation.clone(),
        seqno: entries.len() as u64,
    };

    let resync = |reason: &str| Drain::FullResync {
        entries: entries.clone(),
        cursor: current.clone(),
        reason: reason.to_owned(),
    };

    let Some(cursor) = cursor else {
        return Ok(resync("no cursor"));
    };
    if cursor.generation != format.generation {
        // The generation changed under the holder, so no arithmetic on `seqno`
        // means anything. This is the GC handshake.
        return Ok(resync("generation changed"));
    }
    let Ok(seen) = usize::try_from(cursor.seqno) else {
        return Ok(resync("cursor out of range"));
    };
    if seen > entries.len() {
        // Ahead of the log: the log was rewritten shorter. Never a negative
        // delta — resync instead of inventing one.
        return Ok(resync("cursor past the end of the log"));
    }
    Ok(Drain::Delta {
        entries: entries[seen..].to_vec(),
        cursor: current,
    })
}

/// Start a new generation, invalidating every outstanding cursor.
///
/// GC's half of the handshake. Called after records are collected, so a holder
/// that resyncs sees the post-GC world rather than a delta that references
/// records which no longer exist.
///
/// # Errors
///
/// Returns an error when the format or the merged log cannot be written.
pub fn new_generation(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Result<Format> {
    let mut format = match open(cache, store_dir)? {
        Access::Writable(format) => format,
        // A degraded binary must not rotate a generation it cannot write.
        Access::DegradedReadOnly { format, .. } => return Ok(format),
    };
    format.generation = mint_generation(store_dir, format.seqno.wrapping_add(1));
    format.seqno = 0;
    write_merged(cache, store_dir, &[])?;
    write_format(cache, store_dir, &format)?;
    Ok(format)
}

/// What a migration did, as pointer-only counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Migrated {
    /// Records rewritten into the current version.
    pub records: usize,
    /// The version the store was written in before.
    pub from: u32,
    /// The version it is written in now.
    pub to: u32,
}

/// Upgrade the store to this binary's record version. The **only** upgrade path.
///
/// Explicit because an implicit upgrade on a read path would rewrite a store
/// that an older binary in another worktree is still using, turning a routine
/// `check` into an outage for a sibling session.
///
/// # Errors
///
/// Returns an error when the store is newer than this binary, or when a record
/// or the format cannot be read or written.
pub fn migrate(cache: &crate::run_cache::ParseCache, store_dir: &Path) -> Result<Migrated> {
    let format = match open(cache, store_dir)? {
        Access::Writable(format) => format,
        Access::DegradedReadOnly { reason, .. } => {
            return Err(crate::error::UsageError::raise(reason));
        }
    };
    let from = format.findings_schema;
    if from == FINDINGS_SCHEMA {
        return Ok(Migrated {
            records: 0,
            from,
            to: FINDINGS_SCHEMA,
        });
    }
    let mut records = 0;
    for mut record in crate::findings::load_all(cache, store_dir)? {
        record.schema = FINDINGS_SCHEMA;
        crate::findings::save_one(cache, store_dir, &record)?;
        records += 1;
    }
    let upgraded = Format {
        findings_schema: FINDINGS_SCHEMA,
        ..format
    };
    write_format(cache, store_dir, &upgraded)?;
    Ok(Migrated {
        records,
        from,
        to: FINDINGS_SCHEMA,
    })
}

/// Drop shard files for worktrees that no longer exist.
///
/// Shards are keyed by worktree, and worktrees here are ephemeral; without this
/// the shard directory grows without bound. Entries are already folded into the
/// records by then, so nothing is lost.
///
/// # Errors
///
/// Returns an error when a shard cannot be removed.
pub fn gc_shards(
    cache: &crate::run_cache::ParseCache,
    store_dir: &Path,
    live: &BTreeSet<String>,
) -> Result<usize> {
    let files = cache.files();
    let dir = shards_dir(store_dir);
    let Ok(names) = files.list(&dir) else {
        return Ok(0);
    };
    let mut dropped = 0;
    for path in names
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
    {
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if live.contains(stem) {
            continue;
        }
        files
            .remove_file(&path)
            .with_context(|| format!("remove the shard {}", path.display()))?;
        dropped += 1;
    }
    Ok(dropped)
}

/// A pointer line per record: `<identity> <rule> <disposition> <presentation>`.
///
/// Pointer-only (rule 4).
#[must_use]
pub fn disposition_lines(records: &[FindingRecord]) -> Vec<String> {
    records
        .iter()
        .map(|record| {
            let disposition = record.disposition.map_or("unsettled", Disposition::as_str);
            let presentation = match record.presentation {
                Presentation::Shown => "shown",
                Presentation::NotShown(_) => "not-shown",
            };
            format!(
                "{} {} {disposition} {presentation}",
                record.identity.fingerprint.to_hex(),
                record.rule
            )
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    use crate::findings::{Context, FINDINGS_SCHEMA, Instance, NotShown, Observation};
    use crate::identity::{FindingKind, SpanNormalization, StoredIdentity, code_fingerprint};
    use crate::severity::{AdvisoryTier, RuleSeverity};

    /// The store's path on the case's own in-memory filesystem: nothing on
    /// disk, so no two cases share it and none needs removing.
    fn store(name: &str) -> PathBuf {
        PathBuf::from(format!("/batten-journal-case/{name}"))
    }

    /// The case's parse cache, over a fresh in-memory filesystem (AU31).
    fn held_cache() -> crate::run_cache::ParseCache {
        crate::run_cache::ParseCache::off()
            .with_files(std::sync::Arc::new(crate::fsio::memory::Memory::new()))
    }

    /// `path` holding `bytes`, written through the case's filesystem.
    fn write_in(
        cache: &crate::run_cache::ParseCache,
        path: impl AsRef<Path>,
        bytes: impl AsRef<[u8]>,
    ) -> std::io::Result<()> {
        cache.files().replace(path.as_ref(), bytes.as_ref())
    }

    /// The text at `path`, read through the case's filesystem.
    fn text_in(
        cache: &crate::run_cache::ParseCache,
        path: impl AsRef<Path>,
    ) -> std::io::Result<String> {
        cache.files().source_text(path.as_ref())
    }

    /// `path` and its parents made, through the case's filesystem.
    fn dir_in(cache: &crate::run_cache::ParseCache, path: impl AsRef<Path>) -> std::io::Result<()> {
        cache.files().create_dir_all(path.as_ref())
    }

    /// The file at `path` removed, through the case's filesystem.
    fn remove_in(
        cache: &crate::run_cache::ParseCache,
        path: impl AsRef<Path>,
    ) -> std::io::Result<()> {
        cache.files().remove_file(path.as_ref())
    }

    /// The names in the directory at `path`, sorted, through the case's
    /// filesystem.
    fn names_in(
        cache: &crate::run_cache::ParseCache,
        path: impl AsRef<Path>,
    ) -> std::io::Result<Vec<String>> {
        cache.files().list(path.as_ref())
    }

    fn identity_for(span: &str) -> StoredIdentity {
        StoredIdentity::new(
            FindingKind::Code,
            code_fingerprint("r", "src/a.rs", span, SpanNormalization::Collapsed).unwrap(),
        )
    }

    fn record_for(span: &str) -> FindingRecord {
        FindingRecord {
            schema: FINDINGS_SCHEMA,
            identity: identity_for(span),
            rule: "r".to_owned(),
            severity: RuleSeverity::Deny,
            tier: AdvisoryTier::Warning,
            disposition: None,
            presentation: Presentation::Shown,
            check: Some(crate::findings::Check::Reevaluate),
            remediation: Some(crate::findings::Remediation::NoFix("fixture".to_owned())),
            instances: vec![Instance {
                context: Context::new("refs/heads/a"),
                occurrences: Observation::Observed(1),
                observed_at_commit: "0".repeat(40),
                worktree_path: None,
                path: "src/a.rs".to_owned(),
                line: Some(1),
            }],
        }
    }

    fn entry_for(span: &str, disposition: Disposition) -> Entry {
        Entry {
            identity: identity_for(span).fingerprint.to_hex(),
            rule: "r".to_owned(),
            origin: Origin::Scan,
            context: None,
            observation: None,
            disposition: Some(disposition),
            presentation: Presentation::Shown,
            at: None,
        }
    }

    /// CLOUD-2509: an append's stamp is the pinned reading in nanoseconds,
    /// saturating rather than wrapping. Fails by: a constant `0` or `1` in place
    /// of the reading, which no unpinned case could tell from a real one. The
    /// reading is a whole 100 ns because Windows' clock keeps no finer.
    #[test]
    fn the_stamp_is_the_readings_nanoseconds() {
        let epoch = std::time::UNIX_EPOCH;
        let at = |instant| now_nanos(&batten_ambient::clock::Clock::fake_at(instant));
        assert_eq!(at(epoch + std::time::Duration::from_nanos(4_200)), 4_200);
        let beyond = epoch + std::time::Duration::from_secs(u64::MAX / 1_000_000_000 + 1);
        assert_eq!(at(beyond), u64::MAX);
    }

    #[test]
    fn conflicting_shards_converge_in_either_order() {
        let cache = held_cache();
        // Acceptance (a): the precedence join is commutative, so two worktrees
        // racing to settle one finding land the same store whichever merges
        // first. Driven through the real shard files, not the enum alone.
        let mut settled = Vec::new();
        for order in [
            [Disposition::RejectedWrong, Disposition::Acted],
            [Disposition::Acted, Disposition::RejectedWrong],
        ] {
            let dir = store(&format!("converge-{}", order[0].as_str()));
            crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
            append(&cache, &dir, "shard-a", &entry_for("TODO", order[0])).unwrap();
            append(&cache, &dir, "shard-b", &entry_for("TODO", order[1])).unwrap();
            assert!(matches!(merge(&cache, &dir).unwrap(), Merge::Merged { .. }));
            let records = crate::findings::load_all(&cache, &dir).unwrap();
            settled.push(records[0].disposition);
        }
        assert_eq!(settled[0], settled[1], "the merge must commute");
        assert_eq!(
            settled[0],
            Some(Disposition::Acted),
            "acted outranks rejected-wrong"
        );
    }

    #[test]
    fn a_second_merge_of_the_same_shards_changes_nothing() {
        let cache = held_cache();
        // Idempotence, the other half of the join law: a merge that raced and
        // lost is safe to repeat.
        let dir = store("idempotent");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::RejectedByDesign),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        let first = crate::findings::load_all(&cache, &dir).unwrap();
        merge(&cache, &dir).unwrap();
        let second = crate::findings::load_all(&cache, &dir).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn a_merge_rewrites_only_the_records_its_fold_changed() {
        let cache = held_cache();
        // THE COST HALF of idempotence. Every merge replays every shard, so a
        // merge that wrote the record once per entry paid the log's whole history
        // in fsyncs on every run (354k renames for 229 records on this repo's own
        // store). The discriminator is the record's bytes: a trailing newline the
        // parse ignores survives only if nothing rewrote the file — portable, where
        // an inode or mtime comparison is not.
        let dir = store("write-once");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        for _ in 0..50 {
            append(
                &cache,
                &dir,
                "shard-a",
                &entry_for("TODO", Disposition::Acted),
            )
            .unwrap();
        }
        merge(&cache, &dir).unwrap();
        let path = names_in(&cache, dir.join("findings"))
            .unwrap()
            .into_iter()
            .map(|name| dir.join("findings").join(name))
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .expect("the record file");
        let marked = format!("{}\n", text_in(&cache, &path).unwrap());
        write_in(&cache, &path, &marked).unwrap();
        merge(&cache, &dir).unwrap();
        assert_eq!(
            text_in(&cache, &path).unwrap(),
            marked,
            "a merge whose fold changed nothing must not rewrite the record"
        );
        assert_eq!(
            crate::findings::load_all(&cache, &dir).unwrap()[0].disposition,
            Some(Disposition::Acted)
        );
    }

    #[test]
    fn a_held_lock_reports_busy_and_never_an_error() {
        let cache = held_cache();
        // Lock contention must be an outcome, not a failure: the entries are
        // already durable, and a hook that turned this into a deny would refuse
        // an honest session over a race.
        let dir = store("busy");
        dir_in(&cache, journal_dir(&dir)).unwrap();
        let held = cache
            .files()
            .try_lock(&journal_dir(&dir).join(LOCK_FILE))
            .unwrap()
            .expect("the case takes the lock first");
        assert_eq!(merge(&cache, &dir).unwrap(), Merge::Busy);
        drop(held);
    }

    #[test]
    fn a_stale_generation_forces_a_full_resync() {
        let cache = held_cache();
        // Acceptance (d): a cursor from a dead generation cannot be turned into
        // a delta, so the handshake hands back everything.
        let dir = store("resync");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();

        let first = since(&cache, &dir, None).unwrap();
        assert!(
            matches!(first, Drain::FullResync { .. }),
            "no cursor resyncs"
        );
        let cursor = first.cursor().clone();

        // Caught up: nothing new.
        let caught_up = since(&cache, &dir, Some(&cursor)).unwrap();
        assert!(matches!(caught_up, Drain::Delta { .. }));
        assert!(caught_up.entries().is_empty());

        // GC rotates the generation, and the same cursor is now unusable.
        new_generation(&cache, &dir).unwrap();
        let after = since(&cache, &dir, Some(&cursor)).unwrap();
        assert!(
            matches!(after, Drain::FullResync { .. }),
            "a cursor from a dead generation must resync, never delta"
        );
    }

    #[test]
    fn a_cursor_past_the_end_resyncs_rather_than_underflowing() {
        let cache = held_cache();
        let dir = store("past-end");
        merge(&cache, &dir).unwrap();
        let format = open(&cache, &dir).unwrap().format().clone();
        let ahead = Cursor {
            generation: format.generation,
            seqno: 99,
        };
        assert!(matches!(
            since(&cache, &dir, Some(&ahead)).unwrap(),
            Drain::FullResync { .. }
        ));
    }

    #[test]
    fn a_newer_store_is_read_only_never_an_error() {
        let cache = held_cache();
        // Degraded read-only: dedupe keeps working, writes do not, and nothing
        // on this path denies.
        let dir = store("degraded");
        write_format(
            &cache,
            &dir,
            &Format {
                schema: JOURNAL_SCHEMA,
                findings_schema: FINDINGS_SCHEMA + 1,
                generation: "f".repeat(64),
                seqno: 0,
                folded: BTreeMap::new(),
            },
        )
        .unwrap();
        let access = open(&cache, &dir).unwrap();
        assert!(!access.is_writable());
        assert!(matches!(access, Access::DegradedReadOnly { .. }));
        // A merge against it must not advance the log.
        assert!(matches!(
            merge(&cache, &dir).unwrap(),
            Merge::Merged { applied: 0, .. }
        ));
        // And migrating down is refused rather than silently truncating fields.
        assert!(migrate(&cache, &dir).is_err());
    }

    #[test]
    fn migrate_upgrades_an_older_store_and_is_the_only_upgrade() {
        let cache = held_cache();
        let dir = store("migrate");
        // A store written in the oldest version, holding one record.
        let mut old = record_for("TODO");
        old.schema = FINDINGS_SCHEMA_MIN;
        crate::findings::save_one(&cache, &dir, &old).unwrap();
        write_format(
            &cache,
            &dir,
            &Format {
                schema: JOURNAL_SCHEMA,
                findings_schema: FINDINGS_SCHEMA_MIN,
                generation: "a".repeat(64),
                seqno: 0,
                folded: BTreeMap::new(),
            },
        )
        .unwrap();

        // Opening does NOT upgrade it — that is the no-implicit-upgrade law.
        assert_eq!(
            open(&cache, &dir).unwrap().format().findings_schema,
            FINDINGS_SCHEMA_MIN
        );

        let migrated = migrate(&cache, &dir).unwrap();
        assert_eq!(migrated.from, FINDINGS_SCHEMA_MIN);
        assert_eq!(migrated.to, FINDINGS_SCHEMA);
        assert_eq!(migrated.records, 1);
        assert_eq!(
            open(&cache, &dir).unwrap().format().findings_schema,
            FINDINGS_SCHEMA
        );
    }

    #[test]
    fn shards_are_dropped_when_their_worktree_dies() {
        let cache = held_cache();
        let dir = store("shard-gc");
        append(
            &cache,
            &dir,
            "alive",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        append(&cache, &dir, "dead", &entry_for("TODO", Disposition::Acted)).unwrap();
        let live: BTreeSet<String> = ["alive".to_owned()].into_iter().collect();
        assert_eq!(gc_shards(&cache, &dir, &live).unwrap(), 1);
        assert_eq!(gc_shards(&cache, &dir, &live).unwrap(), 0);
    }

    #[test]
    fn an_unstamped_entry_still_merges_and_sorts_ahead_of_every_stamped_one() {
        let cache = held_cache();
        // WRITE-OLD/READ-BOTH, ASSERTED ON THE ORDERING AND NOT ONLY ON THE PARSE
        // (CLOUD-1252). A binary predating `Entry::at` writes lines with no stamp,
        // and a store can hold both kinds at once for as long as a fleet is mixed.
        // Those lines say nothing about when they were written, so they must not
        // be guessed a time: `None` sorts below every `Some`, which puts them at
        // the FRONT of the merged log in their own shard order — the only position
        // that claims nothing.
        let dir = store("unstamped-order");
        // Written by hand rather than through `append`, because `append` is
        // exactly what stamps: this is the older binary's bytes, and there is no
        // other way to produce them from this one.
        let old = batten_facts::json::to_string(&Entry {
            identity: identity_for("TODO").fingerprint.to_hex(),
            rule: "old".to_owned(),
            origin: Origin::Scan,
            context: None,
            observation: Some(Observation::Observed(1)),
            disposition: None,
            presentation: Presentation::Shown,
            at: None,
        })
        .unwrap();
        // `zzz` sorts ABOVE `aaa`, so path order alone would put the stamped entry
        // second. The stamp is what has to decide, in the other direction.
        append_line(&cache, &dir, "zzz", &old).unwrap();
        append(&cache, &dir, "aaa", &entry_for("TODO", Disposition::Acted)).unwrap();

        let merged = read_shards(&cache, &dir).unwrap();
        assert_eq!(merged.len(), 2, "no entry is dropped by the sort");
        assert_eq!(
            merged[0].rule, "old",
            "the unstamped entry leads: {merged:?}"
        );
        assert!(merged[0].at.is_none());
        assert!(merged[1].at.is_some(), "and `append` stamped the other");
    }

    #[test]
    fn a_shard_id_is_stable_per_worktree() {
        // Per worktree, not per process: a per-process id would mint a shard
        // file per invocation and GC none of them.
        let path = Path::new("/tmp/wt");
        assert_eq!(shard_id(path), shard_id(path));
        assert_ne!(shard_id(path), shard_id(Path::new("/tmp/other")));
    }

    #[test]
    fn a_not_shown_entry_round_trips_its_reason() {
        let entry = Entry {
            identity: identity_for("TODO").fingerprint.to_hex(),
            rule: "r".to_owned(),
            origin: Origin::Drain,
            context: None,
            observation: None,
            disposition: None,
            presentation: Presentation::NotShown(NotShown::OverCardinalityCap),
            at: None,
        };
        let json = batten_facts::json::to_string(&entry).unwrap();
        assert_eq!(batten_facts::json::from_str::<Entry>(&json).unwrap(), entry);
    }

    // Write-old/read-both at the FIELD level (CLOUD-529). An entry written by a
    // binary that predates `origin`, `context` and `observation` must still load,
    // and its silence must read as the truth about those bytes: a drain's
    // presentation statement, no ref, nothing seen. If `origin` defaulted to `Scan`
    // instead, every pre-existing suppression entry would stop being applied to its
    // record the moment this binary shipped.
    #[test]
    fn an_entry_predating_the_evaluation_fields_loads_as_a_drain_saying_nothing() {
        let json = format!(
            r#"{{"identity":"{}","rule":"r","presentation":"shown"}}"#,
            identity_for("TODO").fingerprint.to_hex()
        );
        let entry: Entry = batten_facts::json::from_str(&json).unwrap();
        assert_eq!(entry.origin, Origin::Drain);
        assert_eq!(entry.context, None);
        assert_eq!(entry.observation, None);
    }

    // And the round trip is byte-clean the other way: an entry saying nothing
    // extra serializes to the same bytes an older binary wrote, so a mixed fleet
    // does not rewrite the log into a shape its siblings read differently.
    #[test]
    fn a_drain_entry_that_says_nothing_extra_serializes_no_extra_fields() {
        let entry = Entry {
            identity: identity_for("TODO").fingerprint.to_hex(),
            rule: "r".to_owned(),
            origin: Origin::Drain,
            context: None,
            observation: None,
            disposition: None,
            presentation: Presentation::Shown,
            at: None,
        };
        let json = batten_facts::json::to_string(&entry).unwrap();
        assert!(!json.contains("origin"), "{json}");
        assert!(!json.contains("context"), "{json}");
        assert!(!json.contains("observation"), "{json}");
    }

    // The rule that keeps one field to one authority. A scan journals an
    // evaluation, and every `NotShown` arm is a reason the DRAIN withheld
    // something — so a scan entry must not move `presentation`, or a scan would
    // erase the drain's own suppression record and silently move the denominator
    // `effective_fp_rates` divides by.
    #[test]
    fn a_scan_entry_never_overwrites_the_drains_presentation() {
        let cache = held_cache();
        let dir = store("scan-presentation");
        let mut record = record_for("TODO");
        record.presentation = Presentation::NotShown(NotShown::DrainSuppressed);
        crate::findings::save_one(&cache, &dir, &record).unwrap();

        let fingerprint = record.identity.fingerprint;
        append(
            &cache,
            &dir,
            "shard",
            &Entry {
                identity: fingerprint.to_hex(),
                rule: "r".to_owned(),
                origin: Origin::Scan,
                context: Some("refs/heads/a".to_owned()),
                observation: Some(Observation::Observed(1)),
                disposition: None,
                presentation: Presentation::Shown,
                at: None,
            },
        )
        .unwrap();
        merge(&cache, &dir).unwrap();

        let folded = crate::findings::load_one(&cache, &dir, fingerprint)
            .unwrap()
            .unwrap();
        assert_eq!(
            folded.presentation,
            Presentation::NotShown(NotShown::DrainSuppressed),
            "the scan said `Shown` and had no standing to"
        );
        // Anti-vacuity: the entry WAS folded — a drain entry from the same shard
        // moves the field, so the assertion above is about the origin and not about
        // the merge having skipped the record.
        append(
            &cache,
            &dir,
            "shard",
            &Entry {
                identity: fingerprint.to_hex(),
                rule: "r".to_owned(),
                origin: Origin::Drain,
                context: None,
                observation: None,
                disposition: None,
                presentation: Presentation::Shown,
                at: None,
            },
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        assert_eq!(
            crate::findings::load_one(&cache, &dir, fingerprint)
                .unwrap()
                .unwrap()
                .presentation,
            Presentation::Shown
        );
    }

    // Occurrence state has exactly one writer, `findings::record`. An evaluation
    // entry carries the observation so the emission plane can read a history, and
    // folding it into the record would make the log a second authority on the
    // field — two writers converging by luck rather than by design.
    #[test]
    fn a_folded_observation_never_reaches_the_record() {
        let cache = held_cache();
        let dir = store("scan-observation");
        let record = record_for("TODO");
        crate::findings::save_one(&cache, &dir, &record).unwrap();
        let fingerprint = record.identity.fingerprint;

        append(
            &cache,
            &dir,
            "shard",
            &Entry {
                identity: fingerprint.to_hex(),
                rule: "r".to_owned(),
                origin: Origin::Scan,
                context: Some("refs/heads/a".to_owned()),
                observation: Some(Observation::Observed(99)),
                disposition: None,
                presentation: Presentation::Shown,
                at: None,
            },
        )
        .unwrap();
        merge(&cache, &dir).unwrap();

        let folded = crate::findings::load_one(&cache, &dir, fingerprint)
            .unwrap()
            .unwrap();
        assert_eq!(
            folded.instances[0].occurrences,
            Observation::Observed(1),
            "the instance still says what the scan that wrote it said"
        );
    }

    // `all` and `since` read the same bytes and differ in what they take: a policy
    // computing a ratio over a window needs the history and must not mint a cursor
    // it does not hold.
    #[test]
    fn all_reads_the_log_without_taking_a_position() {
        let cache = held_cache();
        let dir = store("all-no-cursor");
        assert!(
            all(&cache, &dir).is_empty(),
            "an absent log is an empty one"
        );
        let record = record_for("TODO");
        crate::findings::save_one(&cache, &dir, &record).unwrap();
        append(
            &cache,
            &dir,
            "shard",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        assert_eq!(all(&cache, &dir).len(), 1);
        assert_eq!(
            all(&cache, &dir),
            since(&cache, &dir, None).unwrap().entries().to_vec()
        );
    }

    /// Fails by: a fresh store opened at the oldest record version or left
    /// without its format file, or a pre-journal store opened at the newest.
    #[test]
    fn a_store_opens_at_the_version_its_records_were_written_in() {
        let cache = held_cache();
        let fresh = store("open-fresh");
        let access = open(&cache, &fresh).unwrap();
        assert!(access.is_writable());
        assert_eq!(access.format().findings_schema, FINDINGS_SCHEMA);
        assert!(
            cache.files().exists(&format_path(&fresh)),
            "a fresh store records its format"
        );

        let legacy = store("open-legacy");
        crate::findings::save_one(&cache, &legacy, &record_for("TODO")).unwrap();
        let access = open(&cache, &legacy).unwrap();
        assert_eq!(access.format().findings_schema, FINDINGS_SCHEMA_MIN);
        assert!(
            !cache.files().exists(&format_path(&legacy)),
            "migration writes it, not open"
        );
        let degraded = Access::DegradedReadOnly {
            format: access.format().clone(),
            reason: String::new(),
        };
        assert!(!degraded.is_writable());
    }

    /// Fails by: two generations minted alike, which would accept a stale
    /// cursor as current.
    #[test]
    fn every_generation_is_new() {
        let dir = store("generation");
        let first = mint_generation(&dir, 0);
        assert_ne!(first, mint_generation(&dir, 1));
        assert!(!first.is_empty());
    }

    /// Fails by: a non-shard file or a blank line folded as a record, or the
    /// healing append leaving a torn fragment to glue onto its record.
    #[test]
    fn a_fold_reads_whole_lines_of_shards_and_a_healing_append_drops_a_torn_tail() {
        let cache = held_cache();
        let dir = store("fold-lines");
        let shards = shards_dir(&dir);
        dir_in(&cache, &shards).unwrap();
        write_in(&cache, shards.join("a.jsonl"), "x\n\ny\ntorn").unwrap();
        write_in(&cache, shards.join("b.txt"), "z\n").unwrap();
        assert_eq!(
            fold_lines(&cache, &dir),
            Fold::Records(vec!["x".to_owned(), "y".to_owned()])
        );
        append_line_healing(&cache, &dir, "a", "w").unwrap();
        assert_eq!(
            fold_lines(&cache, &dir),
            Fold::Records(vec!["x".to_owned(), "y".to_owned(), "w".to_owned()])
        );
    }

    /// CLOUD-2820. Fails by: a merge re-applying an entry it already folded, so a
    /// finding reopened after a key loss (the one bypass of the disposition
    /// join, CLOUD-529) is settled again by the next merge.
    #[test]
    fn a_reopened_finding_stays_open_across_a_merge() {
        let cache = held_cache();
        let dir = store("reopen-holds");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        let mut record = crate::findings::load_all(&cache, &dir).unwrap().remove(0);
        assert_eq!(record.disposition, Some(Disposition::Acted));
        assert!(record.reopen());
        crate::findings::save_one(&cache, &dir, &record).unwrap();
        merge(&cache, &dir).unwrap();
        assert_eq!(
            crate::findings::load_all(&cache, &dir).unwrap()[0].disposition,
            None,
            "a folded entry must not be folded again over a reopen"
        );
    }

    /// CLOUD-2820. Fails by: a merge with no new shard bytes rewriting the
    /// merged log, the O(log) cost every `stop` paid. A trailing line the
    /// reader skips survives only if nothing rewrote the file.
    #[test]
    fn a_merge_with_no_new_entries_touches_no_record() {
        let cache = held_cache();
        let dir = store("no-new-entries");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        let merged = merged_path(&dir);
        let marked = format!("{}\n", text_in(&cache, &merged).unwrap());
        write_in(&cache, &merged, &marked).unwrap();
        assert!(matches!(
            merge(&cache, &dir).unwrap(),
            Merge::Merged { applied: 0, .. }
        ));
        assert_eq!(
            text_in(&cache, &merged).unwrap(),
            marked,
            "a merge with nothing new must not rewrite the merged log"
        );
    }

    /// Fails by: a store that has never folded a byte (`seqno` 0, no marks)
    /// taken for one whose marks were lost, so an empty merge replays and
    /// rewrites the merged log.
    #[test]
    fn a_merge_of_a_store_that_never_folded_does_not_replay() {
        let cache = held_cache();
        let dir = store("never-folded");
        merge(&cache, &dir).unwrap();
        let merged = merged_path(&dir);
        write_in(&cache, &merged, "marker\n").unwrap();
        assert!(matches!(
            merge(&cache, &dir).unwrap(),
            Merge::Merged { applied: 0, .. }
        ));
        assert_eq!(
            text_in(&cache, &merged).unwrap(),
            "marker\n",
            "a store with nothing folded and nothing new is not replayed"
        );
    }

    /// Fails by: a pending file that cannot be removed for any reason but
    /// absence read as removed, so the stale entries stay behind silently.
    #[test]
    fn a_pending_file_that_cannot_be_removed_is_an_error() {
        let cache = held_cache();
        let dir = store("pending-unremovable");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        dir_in(&cache, pending_path(&dir).join("occupied")).unwrap();
        assert!(merge(&cache, &dir).is_err());
    }

    /// CLOUD-2820. Fails by: an entry whose record did not exist yet being lost
    /// once its shard bytes are behind the high-water mark.
    #[test]
    fn an_entry_whose_record_appears_later_is_folded_then() {
        let cache = held_cache();
        let dir = store("record-later");
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("LATER", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        assert!(crate::findings::load_all(&cache, &dir).unwrap().is_empty());
        crate::findings::save_one(&cache, &dir, &record_for("LATER")).unwrap();
        merge(&cache, &dir).unwrap();
        assert_eq!(
            crate::findings::load_all(&cache, &dir).unwrap()[0].disposition,
            Some(Disposition::Acted),
            "the pending entry is folded once its record exists"
        );
    }

    /// CLOUD-2820. Fails by: folding in two rounds landing other records or
    /// another merged log than folding once, with distinct stamps and no reopen.
    #[test]
    fn incremental_and_full_merges_land_the_same_records() {
        let cache = held_cache();
        let entries: Vec<(&str, Entry)> = (0_u64..12)
            .map(|i| {
                let span = if i % 3 == 0 { "ONE" } else { "TWO" };
                let disposition =
                    [Disposition::RejectedWrong, Disposition::Acted][(i % 2) as usize];
                let mut entry = entry_for(span, disposition);
                entry.at = Some(1_000 + 7 * i);
                (if i % 2 == 0 { "shard-a" } else { "shard-b" }, entry)
            })
            .collect();
        let land = |name: &str, rounds: &[std::ops::Range<usize>]| {
            let dir = store(name);
            for span in ["ONE", "TWO"] {
                crate::findings::save_one(&cache, &dir, &record_for(span)).unwrap();
            }
            for round in rounds {
                for (shard, entry) in &entries[round.clone()] {
                    append(&cache, &dir, shard, entry).unwrap();
                }
                merge(&cache, &dir).unwrap();
            }
            (
                crate::findings::load_all(&cache, &dir).unwrap(),
                text_in(&cache, merged_path(&dir)).unwrap(),
            )
        };
        assert_eq!(
            land("fold-once", std::slice::from_ref(&(0..12))),
            land("fold-twice", &[0..5, 5..12])
        );
    }

    /// A store with a merged log but no marks (written before marks existed)
    /// takes the full replay, never an incremental fold of every shard byte
    /// onto the log it already holds.
    ///
    /// Fails by: that store read as marked-and-grown, so every entry lands in
    /// the merged log a second time and `seqno` counts it twice.
    #[test]
    fn a_log_with_no_marks_is_replayed_rather_than_appended_to() {
        let cache = held_cache();
        let dir = store("unmarked-log");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        for _ in 0..2 {
            append(
                &cache,
                &dir,
                "shard-a",
                &entry_for("TODO", Disposition::Acted),
            )
            .unwrap();
        }
        merge(&cache, &dir).unwrap();
        let mut format = open(&cache, &dir).unwrap().format().clone();
        assert_eq!(format.seqno, 2, "the premise: a log of two entries");
        assert!(!format.folded.is_empty(), "the premise: the merge marked");
        format.folded.clear();
        write_format(&cache, &dir, &format).unwrap();
        let Merge::Merged { format, .. } = merge(&cache, &dir).unwrap() else {
            panic!("the lock is free");
        };
        assert_eq!(format.seqno, 2);
        assert!(!format.folded.is_empty(), "the replay marks every shard");
        assert_eq!(
            text_in(&cache, merged_path(&dir)).unwrap().lines().count(),
            2
        );
    }

    /// Fails by: an incremental merge marking a shard short of the newline that
    /// ends its last whole line, so the next merge re-reads a byte it already
    /// folded rather than starting where the fold stopped.
    #[test]
    fn an_incremental_merge_marks_a_shard_through_its_last_newline() {
        let cache = held_cache();
        let dir = store("mark-through-newline");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        let sizes = shard_sizes(&cache, &dir);
        // The premise: one shard, ending on the newline its one entry wrote.
        assert_eq!(sizes.len(), 1, "{sizes:?}");
        let Merge::Merged { format, .. } = merge(&cache, &dir).unwrap() else {
            panic!("the lock is free");
        };
        assert_eq!(format.folded, sizes);
    }

    /// Fails by: a merge reporting a count other than the entries it applied.
    #[test]
    fn a_merge_counts_every_entry_it_applied() {
        let cache = held_cache();
        let dir = store("merge-count");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        for _ in 0..2 {
            append(
                &cache,
                &dir,
                "shard",
                &entry_for("TODO", Disposition::Acted),
            )
            .unwrap();
        }
        assert!(matches!(
            merge(&cache, &dir).unwrap(),
            Merge::Merged { applied: 2, .. }
        ));
    }

    /// Fails by: the marks' two vouchers joined by `||`, so a marked shard that
    /// is gone is merged incrementally over marks that no longer describe the
    /// shards, rather than replayed.
    #[test]
    fn a_marked_shard_that_is_gone_forces_a_replay() {
        let cache = held_cache();
        let dir = store("merge-gone");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        append(
            &cache,
            &dir,
            "shard-b",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        let gone = names_in(&cache, shards_dir(&dir))
            .unwrap()
            .into_iter()
            .map(|name| shards_dir(&dir).join(name))
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("shard-b"))
            })
            .expect("the second shard's file");
        remove_in(&cache, gone).unwrap();
        let Merge::Merged { format, applied } = merge(&cache, &dir).unwrap() else {
            panic!("the merge ran");
        };
        assert_eq!(applied, 1, "the remaining shard is replayed");
        assert_eq!(format.folded.len(), 1, "{:?}", format.folded);
    }

    /// Fails by: a shard shorter than its mark (truncated or replaced) read
    /// past that mark as if it had only grown, so what it now holds is never
    /// folded; only the full replay reads it.
    #[test]
    fn a_shard_shorter_than_its_mark_is_replayed() {
        let cache = held_cache();
        let dir = store("merge-shorter");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        for _ in 0..2 {
            append(
                &cache,
                &dir,
                "shard",
                &entry_for("TODO", Disposition::Acted),
            )
            .unwrap();
        }
        assert!(matches!(
            merge(&cache, &dir).unwrap(),
            Merge::Merged { applied: 2, .. }
        ));
        let shard = shards_dir(&dir).join("shard.jsonl");
        let text = text_in(&cache, &shard).unwrap();
        let first = text.lines().next().unwrap();
        write_in(&cache, &shard, format!("{first}\n")).unwrap();
        assert!(
            matches!(
                merge(&cache, &dir).unwrap(),
                Merge::Merged { applied: 1, .. }
            ),
            "the replay folds the one entry the shorter shard holds"
        );
    }

    /// Fails by: a fresh store (no marks, `seqno` 0) taken for a store with
    /// history and no marks (`>=` for `>`), so its first merge replays and
    /// rewrites the merged log with nothing to fold.
    #[test]
    fn a_fresh_store_with_nothing_to_fold_rewrites_no_merged_log() {
        let cache = held_cache();
        let dir = store("merge-fresh");
        assert!(matches!(
            merge(&cache, &dir).unwrap(),
            Merge::Merged { applied: 0, .. }
        ));
        assert!(!cache.files().exists(&merged_path(&dir)));
    }

    /// Fails by: an incremental merge's mark moved past a torn final fragment,
    /// so once a writer completes that line the next merge reads it from its
    /// middle and the entry is never folded.
    ///
    /// The torn fragment follows a whole new line: a merge that reads nothing
    /// new returns before it writes the marks, so only one that folds an entry
    /// records where it stopped.
    #[test]
    fn a_torn_tail_completed_after_a_merge_is_folded_whole() {
        let cache = held_cache();
        let dir = store("merge-torn-tail");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        for _ in 0..3 {
            append(
                &cache,
                &dir,
                "shard",
                &entry_for("TODO", Disposition::Acted),
            )
            .unwrap();
        }
        let shard = shards_dir(&dir).join("shard.jsonl");
        let whole = text_in(&cache, &shard).unwrap();
        let ends: Vec<usize> = whole.match_indices('\n').map(|(at, _)| at + 1).collect();
        let torn = ends[1] + (ends[2] - ends[1]) / 2;
        write_in(&cache, &shard, &whole[..ends[0]]).unwrap();
        assert!(
            matches!(
                merge(&cache, &dir).unwrap(),
                Merge::Merged { applied: 1, .. }
            ),
            "the first line is folded, and the shard marked"
        );
        // Past the mark now: the incremental read folds the second line and
        // must leave the third's torn fragment behind the mark it records.
        write_in(&cache, &shard, &whole[..torn]).unwrap();
        assert!(
            matches!(
                merge(&cache, &dir).unwrap(),
                Merge::Merged { applied: 1, .. }
            ),
            "the whole second line is folded"
        );
        write_in(&cache, &shard, &whole).unwrap();
        assert!(
            matches!(
                merge(&cache, &dir).unwrap(),
                Merge::Merged { applied: 1, .. }
            ),
            "the completed third line is folded from its start"
        );
    }

    /// Fails by: a record's line carrying anything but its pointers.
    #[test]
    fn a_disposition_line_is_the_records_pointers() {
        let record = record_for("TODO");
        assert_eq!(
            disposition_lines(std::slice::from_ref(&record)),
            vec![format!(
                "{} r unsettled shown",
                record.identity.fingerprint.to_hex()
            )]
        );
    }

    /// Fails by: a merge whose marked shard is gone taken incrementally, so the
    /// gone shard's mark outlives it rather than being replayed away.
    #[test]
    fn a_marked_shard_that_is_gone_forces_the_full_replay() {
        let cache = held_cache();
        let dir = store("shard-gone");
        crate::findings::save_one(&cache, &dir, &record_for("TODO")).unwrap();
        append(
            &cache,
            &dir,
            "shard-a",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        append(
            &cache,
            &dir,
            "shard-b",
            &entry_for("TODO", Disposition::Acted),
        )
        .unwrap();
        merge(&cache, &dir).unwrap();
        let gone = shard_sizes(&cache, &dir).into_keys().next().unwrap();
        remove_in(&cache, shards_dir(&dir).join(&gone)).unwrap();
        let merged = merge(&cache, &dir).unwrap();
        let left = shard_sizes(&cache, &dir);
        assert!(
            matches!(&merged, Merge::Merged { format, .. } if format.folded == left),
            "{merged:?}"
        );
    }
}
