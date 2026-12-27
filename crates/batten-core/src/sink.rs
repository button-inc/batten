//! Production: the records a rule declares, and the boundary writes (CLOUD-851).
//!
//! # The gap this closes
//!
//! Nothing in the model meant "produces". Every path-shaped `Rule` column is an
//! INPUT selector, `Cost` describes what resolving a fact spends, and
//! [`crate::rules::Rule::fix`] is hard-refused with the honest message that
//! serialised fix execution is not a capability this build has. Meanwhile eleven
//! bash programs write records under the git dir, and the retirement campaign has
//! nowhere to put them.
//!
//! # The decision requests, the boundary performs
//!
//! This module is the boundary half, and the split is the whole design.
//! `hook::adjudicate` is contractually pure and three of the four writing hook
//! bodies are on the mediated path, so a sink that wrote from inside the decision
//! would end that. Instead a rule's decision yields a [`Requested`] — a value,
//! carrying no file handle and no resolved branch — and [`perform`] is what turns
//! it into bytes. The shape is [`crate::refusal::Fix::Run`]'s: state the effect,
//! let the boundary that already owns every other write make it happen.
//!
//! # Rule 4 holds harder here than at a report
//!
//! A finding is read by a person; a sink OUTLIVES the run and is read back by a
//! later one. So a record is a digest, a count or nothing — never matched
//! content. [`Requested`] structurally cannot carry a byte of a file, the way
//! `Finding` has no field a matched byte can occupy. `pr-unsubscribed`'s
//! sha256-of-the-answer is the precedent this inherits.
//!
//! # Byte-stability regardless of completion order
//!
//! Source acquisition is concurrent (CLOUD-850), so two rules producing into one
//! journal in whichever order they finish would be a non-deterministic file.
//! [`perform`] sorts before it writes and writes each key once, so the bytes are a
//! function of the request SET rather than of the schedule. §6 asks for exactly
//! that, and `tests/sinks.rs` runs it enough times for an ordering-dependent
//! fan-in to fail rather than asserting it once.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::Result;
use crate::facts::Production;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a rule's produced record is filed under (CLOUD-851).
///
/// Two, and both are answers the BOUNDARY has: the rule's own id, which is
/// constant, and the current branch, which is a fact about the checkout. Deliberately
/// not a free-form string — a key a config could spell arbitrarily is a filename a
/// config could point anywhere, and the store lives under `$GIT_DIR`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum SinkKey {
    /// Filed under the rule's own id: one record per rule, whatever the checkout
    /// is doing. The right key for a journal.
    #[default]
    Rule,
    /// Filed under the current branch, so every commit on it continues to serve
    /// the same record — `claim.<branch>`'s shape, and the reason
    /// [`crate::rules::ReceiptKey::Branch`] exists for the reading half.
    Branch,
}

/// A rule's declared output (CLOUD-851).
///
/// A kind and a key, and nothing else. There is no path column on purpose: a
/// sink that could name its own destination is a config that can write anywhere,
/// and the store's layout is the engine's to own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sink {
    /// Which of the three censused kinds this is, deciding whether the record is
    /// appended, replaced, or merely touched — and whether a later run reads it
    /// back as a fact.
    pub kind: crate::facts::Production,
    /// What the record is filed under.
    #[serde(default)]
    pub key: SinkKey,
}

/// The directory every produced record lives under, relative to the git dir.
///
/// Under `$GIT_DIR` rather than the work tree, for the reason every existing
/// writer already chose it: a produced record is state about this checkout, never
/// a tracked artifact, and a sink that could dirty the working tree would make
/// `batten check` a thing that changes what it is judging.
const STORE: &str = "batten-sinks";

/// One record a rule asked the boundary to write.
///
/// Pointer-only by construction: a rule id, a kind, a key and a digest with a
/// count. There is no field a matched byte can occupy, which is how rule 4 is
/// decided here rather than promised.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Requested {
    /// The rule that asked. First in declaration order because it is the sort
    /// key that makes a fan-in deterministic.
    pub rule: String,
    /// What this record is filed under, UNRESOLVED. A branch is a fact about the
    /// checkout, and resolving one inside the decision is exactly the impurity
    /// this split exists to avoid — so the decision names the key it wants and
    /// [`perform`] is handed the answer.
    pub key: SinkKey,
    /// What kind of record, which decides whether [`perform`] appends, replaces
    /// or merely touches.
    pub kind: Production,
    /// A sha256 over what the rule decided, and the number of findings behind it.
    /// Empty for a [`Production::Marker`], whose only content is its existence.
    pub digest: String,
    /// How many findings the digest covers. A count is a pointer; the findings
    /// themselves are not written.
    pub count: usize,
}

impl Requested {
    /// The one line this record renders as. Byte-stable for a given request.
    #[must_use]
    pub fn render(&self) -> String {
        match self.kind {
            // A marker's content is its existence, so it has none. An empty file
            // rather than a token, because any token would be a second thing a
            // reader could come to depend on.
            Production::Marker => String::new(),
            Production::Journal | Production::Baseline => {
                format!("{} {} {}\n", self.rule, self.digest, self.count)
            }
        }
    }
}

/// What DISTINGUISHES one of a rule's records from another, or `None` when the
/// boundary could not look.
///
/// **It is not the destination, and that distinction is the fix for a real
/// collision.** The first version returned the rule id for [`SinkKey::Rule`] and
/// the branch for [`SinkKey::Branch`], and used it as the whole filename — so two
/// branch-keyed rules of one kind resolved to ONE path and the sorted write order
/// decided which record survived, silently. The read side lost the same
/// information the other way: a map keyed on this string alone collapsed a
/// journal and a baseline that shared a branch.
///
/// [`crate::rules::Rule::produces`] is an `Option`, so a rule has at most one
/// sink and **the rule id is already a unique destination**. Putting it in the
/// path as its own segment makes the collision inexpressible rather than
/// refused — no load-time guard to remember, and nothing for a future key to
/// re-open. What is left here is the narrower question this column was always
/// asking: does the rule keep one record, or one per branch?
///
/// Could-not-look is a skip, never a fallback name. A branch-keyed record filed
/// under some stand-in would be read back by a later run as that run's own
/// record, which is a ratchet silently comparing two different subjects — worse
/// than not writing at all.
#[must_use]
fn discriminator(key: SinkKey, branch: Option<&str>) -> Option<String> {
    match key {
        // A literal, not the rule id: the rule is already a path segment, and
        // repeating it here would read as though the two could differ.
        SinkKey::Rule => Some(String::from("rule")),
        SinkKey::Branch => branch.map(str::to_owned),
    }
}

/// One path component, encoded so that DISTINCT inputs stay distinct.
///
/// The escape has to be injective or it reintroduces the collision the rule
/// segment exists to remove. `replace('/', "%2F")` alone is not: it sends both
/// `a/b` and the literal `a%2Fb` to the same component, so two rules with those
/// ids would share a destination and a baseline write would replace the other's
/// record — the same silent loss, arrived at from the other end.
///
/// Escaping the escape character FIRST is what makes it injective, and the order
/// is the whole of it: `%` becomes `%25` before any `/` becomes `%2F`, so no
/// output can be read as an input that produced a different one. Percent
/// encoding's own rule, for percent encoding's own reason.
#[must_use]
fn component(raw: &str) -> String {
    raw.replace('%', "%25").replace('/', "%2F")
}

/// Where one record lives: `<kind>/<rule>/<discriminator>`.
///
/// The rule segment is what makes two rules unable to share a destination. Both
/// remaining segments go through [`component`] rather than being joined raw: a
/// branch nests (`claim.<branch>` is the censused case) and a rule id is a
/// consumer's string, so either could otherwise create directories and let one
/// record shadow another's prefix — a collision nobody would see.
#[must_use]
pub fn path(git_dir: &Path, kind: Production, rule: &str, discriminator: &str) -> PathBuf {
    git_dir
        .join(STORE)
        .join(kind.as_str())
        .join(component(rule))
        .join(component(discriminator))
}

/// Read the records earlier runs produced, for exactly the keys asked for.
///
/// DECLARED KEYS ONLY, never a directory walk: the acquisition is bounded by the
/// ruleset the way `documents` is bounded by declaration, and a walk would make
/// [`crate::facts::PRODUCED`]'s `read` classification a lie by degrees.
///
/// A key with no record is ABSENT from the map rather than present-and-empty. The
/// two are different answers — "no earlier run produced this" against "an earlier
/// run produced nothing" — and the marker kind is exactly the case where
/// collapsing them would make the presence test decide the opposite thing.
/// **AND AN UNREADABLE RECORD IS A THIRD ANSWER, WHICH IS WHY THIS RETURNS A
/// `Result`.** The first version read every key with `if let Ok(text)`, which
/// folded could-not-look into absent: a declared baseline that exists but cannot
/// be read — a permission bit, a truncated write, a non-UTF-8 body — reached the
/// policy as "no earlier run produced this", so the ratchet compared against
/// nothing and passed. That is CLOUD-845's vacuous-pass class arriving through
/// the very map whose doc says the two answers are different. Only
/// [`std::io::ErrorKind::NotFound`] is absence; every other failure is the run's
/// failure, because a policy deciding on facts the engine could not actually
/// read is the outcome this module exists to prevent.
///
/// KEYED BY RULE, which is both unambiguous and the question a module asks.
/// `input.tree.produced["<rule id>"]` reads "what did that rule record last
/// time" — and because a rule has one sink, the kind and the discriminator are
/// properties of that record rather than parts of its address.
/// **WRITE-ONLY KINDS NEVER REACH THE INPUT.** [`Production::reads_back`] is the
/// filter, and wiring it here is what turned that predicate from a statement
/// into a mechanism: without it a journal — this module's "audit trail nothing
/// reads back as a decision input" — was loaded beside the baselines and a
/// policy could decide on its digest. The kind that cannot change a verdict is
/// the safe kind precisely because nothing can read it.
///
/// # Errors
///
/// Any filesystem error other than `NotFound` while reading a DECLARED record.
pub fn store(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    declared: &BTreeSet<Declared>,
) -> std::io::Result<BTreeMap<String, String>> {
    let mut records = BTreeMap::new();
    for entry in declared.iter().filter(|entry| entry.kind.reads_back()) {
        match files.source_text(&path(
            git_dir,
            entry.kind,
            &entry.rule,
            &entry.discriminator,
        )) {
            Ok(text) => {
                records.insert(entry.rule.clone(), text);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(records)
}

/// One record a rule set declares, fully addressed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Declared {
    /// The rule that owns it — the segment that makes the address unique.
    pub rule: String,
    /// Which kind of record.
    pub kind: Production,
    /// Which of that rule's records: the literal `rule`, or a branch.
    pub discriminator: String,
}

/// Every record a rule set's sinks address, for [`store`] to acquire before the
/// run.
///
/// Resolved here, at the boundary, for [`discriminator`]'s reason: the read half
/// has to look under the same address the write half filed it under, and the
/// branch is the caller's answer about the checkout rather than the rule's.
#[must_use]
pub fn declared_records<'a>(
    sinks: impl IntoIterator<Item = (&'a str, &'a Sink)>,
    branch: Option<&str>,
) -> BTreeSet<Declared> {
    sinks
        .into_iter()
        .filter_map(|(rule, sink)| {
            Some(Declared {
                rule: rule.to_owned(),
                kind: sink.kind,
                discriminator: discriminator(sink.key, branch)?,
            })
        })
        .collect()
}

/// Whether any rule in the set declares a sink at all (CLOUD-851).
///
/// **The guard that keeps the common run free.** Acquiring the store means
/// locating the git dir and, for a branch-keyed sink, reading HEAD — and doing
/// that unconditionally cost `check` a measured p50 of 4.76ms -> 10.01ms
/// (2.103x), well past `perf-compare`'s 1.30 threshold, for a question no rule
/// had asked. `receipt::verdicts` states the same rule one channel over: a
/// caller must not pay a git invocation for a question it never asks.
#[must_use]
pub fn any_declared<'a>(mut sinks: impl Iterator<Item = (&'a str, &'a Sink)>) -> bool {
    sinks.next().is_some()
}

/// Whether any declared sink is keyed by BRANCH.
///
/// Split from [`any_declared`] for the same economy one step finer: a rule set
/// whose sinks are all rule-keyed needs no branch, and resolving one would be a
/// second read nobody asked for.
#[must_use]
pub fn any_branch_keyed<'a>(mut sinks: impl Iterator<Item = (&'a str, &'a Sink)>) -> bool {
    sinks.any(|(_, sink)| sink.key == SinkKey::Branch)
}

/// Write every requested record, and answer how many reached disk.
///
/// # Byte-stability
///
/// The requests are sorted and each key is written once per call, so the bytes
/// are a function of the request set rather than of the order the rules finished
/// in. A journal accumulates across CALLS, which is what a journal is; within one
/// call its added lines are ordered by rule id.
///
/// # Errors
///
/// Propagates a failure to create the store or to write a record. A caller on the
/// mediated path treats that as *could not record*: a boundary that cannot write
/// a fact must never become the reason work stops.
pub fn perform(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    branch: Option<&str>,
    requested: &[Requested],
) -> Result<usize> {
    let mut sorted: Vec<&Requested> = requested.iter().collect();
    sorted.sort();
    sorted.dedup();

    // Grouped by destination so a journal's lines for one call are one write in
    // rule order, rather than an append per request whose interleaving with
    // another process's would depend on timing.
    let mut appended: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut replaced: BTreeMap<PathBuf, String> = BTreeMap::new();
    for request in sorted {
        let Some(discriminator) = discriminator(request.key, branch) else {
            continue;
        };
        let at = path(git_dir, request.kind, &request.rule, &discriminator);
        match request.kind {
            Production::Journal => appended.entry(at).or_default().push_str(&request.render()),
            Production::Baseline | Production::Marker => {
                replaced.insert(at, request.render());
            }
        }
    }

    let mut written = 0usize;
    for (at, text) in &replaced {
        write_record(files, at, text, false)?;
        written += 1;
    }
    for (at, text) in &appended {
        write_record(files, at, text, true)?;
        written += 1;
    }
    Ok(written)
}

/// One record's write, creating the store lazily.
///
/// Lazily because a run whose rules declare no sink must leave no directory
/// behind: an empty store is indistinguishable from a store nothing wrote to, and
/// creating one up front would make every run look like a producer.
fn write_record(
    files: &dyn crate::fsio::files::Files,
    at: &Path,
    text: &str,
    append: bool,
) -> Result<()> {
    if let Some(parent) = at.parent() {
        files.create_dir_all(parent)?;
    }
    if append {
        files.append(at, text)?;
    } else {
        files.replace(at, text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails by: a set declaring no sink answered as declaring one, which
    /// makes every run locate the git dir and read HEAD for a store no rule
    /// asked for (CLOUD-851, CLOUD-2789).
    #[test]
    fn no_sink_is_none_declared() {
        assert!(!super::any_declared(std::iter::empty()));
    }

    /// Fails by: a branch-keyed sink not answering, so a branch-keyed record is
    /// read and written under no branch; or a rule-keyed one paying the read.
    #[test]
    fn only_a_branch_keyed_sink_asks_for_the_branch() {
        let rule = Sink {
            kind: Production::Journal,
            key: SinkKey::Rule,
        };
        let branch = Sink {
            kind: Production::Baseline,
            key: SinkKey::Branch,
        };
        assert!(any_branch_keyed([("a", &rule), ("b", &branch)].into_iter()));
        assert!(!any_branch_keyed([("a", &rule)].into_iter()));
    }

    fn request(rule: &str, kind: Production) -> Requested {
        Requested {
            rule: rule.to_owned(),
            key: SinkKey::Rule,
            kind,
            digest: String::from("d"),
            count: 1,
        }
    }

    /// Fails by: a journal's write not counted, so a run that appended reads
    /// as one that wrote less than it did.
    #[test]
    fn every_record_written_is_counted() -> Result<()> {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = Path::new("/git");
        let requested = [
            request("a", Production::Journal),
            request("b", Production::Journal),
            request("c", Production::Baseline),
        ];
        assert_eq!(perform(&files, git_dir, None, &requested)?, 3);
        Ok(())
    }

    /// Fails by: a record written anywhere but the address `store` reads, a
    /// journal's second call replacing its first instead of appending, a
    /// baseline appending instead of replacing, or a write-only kind read back.
    #[test]
    fn what_perform_writes_is_what_store_reads_back() -> Result<()> {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = Path::new("/git");
        let declared = |rule: &str, kind: Production| Declared {
            rule: rule.to_owned(),
            kind,
            discriminator: String::from("rule"),
        };
        let journal = request("j", Production::Journal);
        let baseline = request("b", Production::Baseline);
        perform(&files, git_dir, None, &[journal.clone(), baseline.clone()])?;
        let replaced = Requested {
            count: 2,
            ..baseline
        };
        perform(&files, git_dir, None, &[journal.clone(), replaced.clone()])?;
        let read = store(
            &files,
            git_dir,
            &BTreeSet::from([
                declared("j", Production::Journal),
                declared("b", Production::Baseline),
            ]),
        )?;
        let baselines = BTreeMap::from([(String::from("b"), replaced.render())]);
        assert_eq!(
            read, baselines,
            "a journal is write-only; a baseline is replaced"
        );
        let journal_path = path(git_dir, Production::Journal, "j", "rule");
        assert_eq!(
            crate::fsio::files::Files::source_text(&files, &journal_path)?,
            format!("{}{}", journal.render(), journal.render()),
            "a journal appends across calls"
        );
        Ok(())
    }
}
