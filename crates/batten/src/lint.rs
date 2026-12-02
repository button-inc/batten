//! Config lint: name the policy smells a valid config can still carry
//! (CLOUD-87).
//!
//! Schema validation says the config is *well-formed*; `--config-from` (CLOUD-31)
//! makes CI *judge by* base policy. Neither says "this config parses fine and
//! gates nothing." That is this module's question, and its answer is an exit
//! code rather than advice.
//!
//! # It complements trusted loading, it does not replace it
//!
//! CLOUD-31 makes a weakening *ineffective* — the run is judged by the base ref
//! whatever the branch wrote. This makes the same weakening *visible*, named and
//! located, so a human reviewing the diff sees what was attempted rather than
//! only that the gate held. Both are wanted: one is the control, the other is
//! the alarm.
//!
//! # Two classes of smell, split by what they need
//!
//! * **Single-tree** smells are computable from the working-tree `batten.toml`
//!   alone: a set that is declared and empty, a rule that is switched off.
//! * **Base-ref** smells need the trusted base, and reuse
//!   [`crate::trust::weakenings`] — the same comparison `check` reports, keyed
//!   by the same [`crate::trust::WeakeningKind`] ids. There is no second
//!   trusted-load path and no second definition of "weakened"
//!   (Definition of Ready §1).
//!
//! # Absent is not empty
//!
//! A key the config never mentions means "this repository does not use the
//! feature"; a key declared and empty means "this repository uses the feature
//! and it covers nothing." Only the second is a smell. Flagging absence would
//! fire on every minimal config — including a freshly scaffolded one — which is
//! how a lint teaches people to ignore it. The *deletion* of a populated set is
//! caught, but by the base-ref comparison, where it is a weakening rather than a
//! smell.

//! # A deliberate weakening is ADMITTED, and only by a human's recorded answer
//!
//! House style §8 loads policy out of band precisely so a branch cannot lower the
//! bar it is judged by, so there is no flag, environment variable or config key
//! that waives a base-ref smell — anything an author can set at PR time is a
//! self-issued permit. What admits one is a question the host put to its human,
//! with the text presented and the option chosen recorded by the hook in
//! [`crate::asked::LEDGER`] and committed with the change (CLOUD-1078).
//!
//! # Why the trailer and the groom no longer admit
//!
//! Both were written by the author of the weakening. The groom receipt lived under
//! `$GIT_DIR` and never reached a runner, so in CI a `Weakens:` commit trailer was
//! the WHOLE admission — measured: #962's squash self-admitted sixteen, including
//! `protected-removed protected[batten.toml]`. CLOUD-841 had already found the
//! local half of the same shape. The owner's decision was that a weakening occurs
//! only through a clearly explained question whose presented text and selected
//! answer are recorded, which is what [`admissions`] now decides over.

use crate::rules::RuleKindExt as _;
use crate::waiver::WaiverExt as _;
use std::fmt;
use std::path::Path;

use anyhow::Result;
use serde::Deserialize;
use toml::Spanned;

use crate::config;
use crate::config_model::Config;
use crate::findings::line_of;
use crate::severity::RuleSeverity;
use crate::trust;
use crate::trust_pin;

/// Where in `batten.toml` a smell sits.
///
/// Two shapes, because a config has two kinds of location and collapsing them
/// into one is what made a weakening's pointer point nowhere (CLOUD-233):
///
/// * A **single-tree** smell is a span in the working file, so a line is its
///   natural location and `toml::Spanned` supplies it.
/// * A **base-ref weakening** is a *key*. [`trust`] has already located it
///   precisely, and for a key the working tree removed there is no line to
///   have — which is why substituting `0` threw away the only location the
///   pointer ever carried, and why two weakenings of one kind then compared
///   equal and one was silently dropped by `dedup`.
///
/// [`Ord`] is derived, so ordering is total and deterministic: lines first, in
/// numeric order, then keys lexicographically. That is what keeps the report
/// byte-stable for identical input (§6).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Where {
    /// The 1-based line the smell sits on, in the working `batten.toml`.
    Line(usize),
    /// The key path, exactly as `batten.toml` addresses it
    /// (`rule[no-todo].severity`, `protected[crates/**]`).
    Key(String),
}

impl fmt::Display for Where {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Where::Line(line) => write!(f, "{line}"),
            Where::Key(key) => write!(f, "{key}"),
        }
    }
}

/// One policy smell, located in `batten.toml`.
///
/// Pointer-only by construction (non-negotiable rule 4): a location and a stable
/// identifier, never the config bytes that produced it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Smell {
    /// Where the smell sits — a line in the working file, or the key path.
    pub at: Where,
    /// The stable, lowercase smell identifier.
    pub id: SmellId,
}

impl Smell {
    /// The pointer line this smell renders as (§6), without a trailing newline:
    /// `batten.toml:<line-or-key> <smell-id>`.
    ///
    /// Exactly a finding's `path:line rule-id` shape, so a caller that already
    /// parses `check` output needs no second parser. For a base-ref weakening
    /// the location half is the same key path [`trust::Weakening::line`] prints,
    /// so one weakening has one pointer whichever verb reports it.
    #[must_use]
    pub fn line_text(&self) -> String {
        format!(
            "{}:{} {}",
            crate::config_model::CONFIG_FILE,
            self.at,
            self.id
        )
    }
}

/// One `config lint` smell, located by `toml::Spanned` so the pointer carries a
/// line.
///
/// Forwards to [`Smell::line_text`] rather than restating it: CLOUD-371 unifies
/// which types may reach the data channel, never what any of them renders, so
/// the bytes here are the bytes this type already emitted.
impl crate::output::Line for Smell {
    fn line(&self) -> String {
        Smell::line_text(self)
    }
}

/// The one vocabulary of [`Smell::id`] (CLOUD-2379).
///
/// **A TYPE RATHER THAN FOUR PRODUCERS' STRING LITERALS, so an id that cannot be
/// explained cannot be emitted.** Every finding line hops to `batten policy
/// explain '<id>'`, and `explain_name` consulted no smell vocabulary at all — so
/// `test-expectation-changed`, `test-removed` and `deferral-reversible` named a
/// finding nothing could explain. Enumerating the vocabulary is what lets
/// `policy explain` answer it and a census assert that it does; [`SmellId::all`]
/// is that enumeration and [`SmellId::definition`] is exhaustive, so a variant
/// added without a definition fails to compile.
///
/// The two producers that already own an enum delegate to it rather than
/// restating it: [`trust::WeakeningKind`] and [`crate::ci::DriftId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SmellId {
    /// A `protected` set declared in the config but covering nothing.
    EmptyProtectedSet,
    /// As above, for `unlanded`.
    EmptyUnlandedSet,
    /// As above, for `scope`.
    EmptyScopeSet,
    /// A rule that is present but switched off.
    RuleDisabled,
    /// A waiver whose `rule` no `[[rule]]` declares: it suppresses nothing, and
    /// reads in the file as an exemption someone is relying on (CLOUD-208).
    WaiverNamesNoRule,
    /// A waiver whose expiry has passed. It has already stopped suppressing —
    /// this is the alarm that says so, rather than leaving a dead row in the
    /// file forever.
    WaiverExpired,
    /// A policy bundle whose composed rule set will not resolve: two complete
    /// rules conflicting, or a cycle (CLOUD-647).
    ///
    /// **Refused HERE rather than at the gate**, which is the whole reason this
    /// smell exists. Regorus reports a conflict and a recursion at *evaluation*,
    /// never at `add_policy`, so left alone the first thing to discover a cyclic
    /// bundle is a denied tool call — the worst possible moment and the wrong
    /// exit class, where house style §8 wants a config fault refused by `config
    /// lint`.
    PolicySetUnresolvable,
    /// A module inside an enabled bundle that the whole-set sweep never entered
    /// (CLOUD-647).
    ///
    /// **The anti-vacuity term.** A module the sweep did not reach contributes
    /// nothing to the analysis, so every conflict and cycle inside it goes
    /// unreported and the run is green — a policy set that loads clean, passes
    /// every per-row check, and contains a rule that can never fire. That false
    /// green is what this row was opened about, and without this smell the two
    /// above pass on a gate that analysed nothing.
    PolicyModuleUnswept,
    /// A waiver over a rule whose `kind` mints no [`crate::findings::Finding`], so
    /// [`crate::waiver::apply`] never sees one to suppress (CLOUD-293). The
    /// third dead-suppression shape, and the one that survives both the others:
    /// the rule exists, so `waiver-names-no-rule` is satisfied, and the expiry
    /// is in the future, so `waiver-expired` is too.
    WaiverUnreachableKind,
    /// A row the loader could not resolve and dropped (CLOUD-1428).
    ///
    /// **This is the verb CI runs seeing the drop at all.** The file loading
    /// around an unresolvable row is the repair — the alternative was every gate
    /// off at once — but the row itself still enforces nothing, and `config
    /// show` naming it reaches nobody in a pipeline. It is the same class as
    /// `rule-disabled` one step along: a gate that reads as present in the file
    /// and is not one, except that here the author did not choose it.
    RowUnresolved,
    /// A rule that declares neither `fix` nor `no_fix_reason` (CLOUD-1576): a
    /// condemnation shipped without saying whether its repair exists. A load
    /// error would refuse every config predating the column, so it is named here
    /// instead.
    RemedyUndeclared,
    /// A `no_fix_reason` that does not name its remedy class and the missing
    /// substrate, `class N (<substrate>): <why>`
    /// ([`crate::remedy::classified`]).
    ReasonUnclassed,
    /// A deferral whose reversal condition the tree can now show holds
    /// (CLOUD-759).
    DeferralReversed,
    /// A base test that HEAD's code no longer satisfies, or that will not build
    /// there (`batten test replay`).
    TestExpectationChanged,
    /// A base test that HEAD deleted (`batten test replay`).
    TestRemoved,
    /// An `engine` pin some top-level key other than `version` precedes
    /// ([`crate::engine::pin_out_of_order`]). The pin is still read and
    /// followed; the file is invalid until the key is moved to its head, where
    /// every load reads it in a few lines.
    PinOutOfOrder,
    /// A base-ref comparison smell, delegating to the kind [`trust`] already
    /// enumerates.
    Weakening(trust::WeakeningKind),
    /// A host-contract comparison smell, delegating to the id [`crate::ci`]
    /// already enumerates.
    Drift(crate::ci::DriftId),
}

/// Every unit variant of [`SmellId`], and the prefix of [`SmellId::all`].
///
/// Held whole by `every_smell_id_round_trips_and_all_is_whole`, which counts the
/// enum's own unit-variant lines — so a variant added without a row here fails
/// the suite rather than going unenumerated.
const UNITS: &[SmellId] = &[
    SmellId::EmptyProtectedSet,
    SmellId::EmptyUnlandedSet,
    SmellId::EmptyScopeSet,
    SmellId::RuleDisabled,
    SmellId::WaiverNamesNoRule,
    SmellId::WaiverExpired,
    SmellId::PolicySetUnresolvable,
    SmellId::PolicyModuleUnswept,
    SmellId::WaiverUnreachableKind,
    SmellId::RowUnresolved,
    SmellId::RemedyUndeclared,
    SmellId::ReasonUnclassed,
    SmellId::DeferralReversed,
    SmellId::TestExpectationChanged,
    SmellId::TestRemoved,
    SmellId::PinOutOfOrder,
];

impl SmellId {
    /// The stable, lowercase identifier a report prints (§6).
    ///
    /// **These are the strings the literals carried**, byte for byte: the
    /// admissions ledger keys on `<id> <at>` and the pointer line renders the
    /// same pair, so a changed spelling would retire an answered admission.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SmellId::EmptyProtectedSet => "empty-protected-set",
            SmellId::EmptyUnlandedSet => "empty-unlanded-set",
            SmellId::EmptyScopeSet => "empty-scope-set",
            SmellId::RuleDisabled => "rule-disabled",
            SmellId::WaiverNamesNoRule => "waiver-names-no-rule",
            SmellId::WaiverExpired => "waiver-expired",
            SmellId::PolicySetUnresolvable => "policy-set-unresolvable",
            SmellId::PolicyModuleUnswept => "policy-module-unswept",
            SmellId::WaiverUnreachableKind => "waiver-unreachable-kind",
            SmellId::RowUnresolved => "config-row-unresolved",
            SmellId::RemedyUndeclared => "remedy-undeclared",
            SmellId::ReasonUnclassed => "fix-reason-unclassed",
            SmellId::DeferralReversed => "deferral-reversible",
            SmellId::TestExpectationChanged => "test-expectation-changed",
            SmellId::TestRemoved => "test-removed",
            SmellId::PinOutOfOrder => "engine-pin-out-of-order",
            SmellId::Weakening(kind) => kind.as_str(),
            SmellId::Drift(drift) => drift.as_str(),
        }
    }

    /// The one-sentence meaning `policy explain` prints (CLOUD-2379).
    ///
    /// **Exhaustive, so a variant added without a definition fails to
    /// compile** — which is the mechanism this type exists to be: an id nothing
    /// explains can no longer reach a report.
    #[must_use]
    pub const fn definition(self) -> &'static str {
        match self {
            SmellId::EmptyProtectedSet => {
                "A `protected` set is declared in the config and covers nothing."
            }
            SmellId::EmptyUnlandedSet => {
                "An `unlanded` set is declared in the config and covers nothing."
            }
            SmellId::EmptyScopeSet => "A `scope` set is declared in the config and covers nothing.",
            SmellId::RuleDisabled => "A rule is present in the config but switched off.",
            SmellId::WaiverNamesNoRule => {
                "A waiver names a rule no `[[rule]]` declares, so it suppresses nothing while \
                 reading as an exemption."
            }
            SmellId::WaiverExpired => {
                "A waiver's expiry has passed, so it has already stopped suppressing."
            }
            SmellId::PolicySetUnresolvable => {
                "A policy bundle's composed rule set will not resolve: two complete rules \
                 conflict, or there is a cycle."
            }
            SmellId::PolicyModuleUnswept => {
                "A module inside an enabled bundle was never entered by the whole-set sweep, so \
                 nothing in it was analysed."
            }
            SmellId::WaiverUnreachableKind => {
                "A waiver covers a rule whose `kind` mints no finding, so there is never one to \
                 suppress."
            }
            SmellId::RowUnresolved => {
                "The loader could not resolve a row and dropped it, so the gate it declares is off. \
                 Where the row needs engine code newer than the pin: push the engine change first, \
                 move the pin to a build that carries it, then push the config."
            }
            SmellId::RemedyUndeclared => {
                "A rule declares neither `fix` nor `no_fix_reason`, so it condemns without saying \
                 whether its repair exists."
            }
            SmellId::ReasonUnclassed => {
                "A `no_fix_reason` does not name its remedy class and the missing substrate, \
                 `class N (<substrate>): <why>`."
            }
            SmellId::DeferralReversed => {
                "A `[[deferral]]`'s reversal condition is one the tree can now show holds, so the \
                 decision it recorded is due to be revisited."
            }
            SmellId::TestExpectationChanged => {
                "A base test that HEAD's code no longer satisfies, or that will not build there."
            }
            SmellId::TestRemoved => "A base test that HEAD deleted.",
            SmellId::PinOutOfOrder => {
                "The `engine` pin is not at the head of the config: a top-level key other than \
                 `version` precedes it. Move the `engine` line to directly under `version`."
            }
            SmellId::Weakening(kind) => kind.definition(),
            SmellId::Drift(drift) => drift.definition(),
        }
    }

    /// Every id this engine can emit, units first and then each delegated
    /// vocabulary whole.
    ///
    /// Derived rather than re-typed, so a kind added to either delegate is
    /// reachable here without an edit — the property
    /// `every_smell_id_resolves_through_policy_explain` leans on.
    ///
    /// No `#[must_use]`: an `Iterator` already carries one, and a second says
    /// nothing a caller does not already get.
    pub fn all() -> impl Iterator<Item = SmellId> {
        UNITS
            .iter()
            .copied()
            .chain(
                trust::WeakeningKind::ALL
                    .iter()
                    .copied()
                    .map(SmellId::Weakening),
            )
            .chain(crate::ci::DriftId::ALL.iter().copied().map(SmellId::Drift))
    }

    /// The inverse of [`SmellId::as_str`], over [`SmellId::all`]; named as the
    /// crate's other token lookups are (`Fact::from_token`, `Effect::from_token`).
    ///
    /// Resolved through `all` rather than through a second `match`, which is
    /// what keeps the two directions from disagreeing.
    #[must_use]
    pub fn from_token(name: &str) -> Option<SmellId> {
        Self::all().find(|id| id.as_str() == name)
    }
}

/// Sorted by [`SmellId::as_str`], never by declaration order.
///
/// [`Smell`] derives `Ord` and `config lint` sorts its findings, so the id's
/// order is part of byte-stable output (§6). A derived order would differ —
/// [`trust::WeakeningKind`]'s declaration order is deliberately not alphabetical
/// — and would silently reorder two smells at one location.
impl Ord for SmellId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for SmellId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SmellId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Writes [`SmellId::as_str`], so `-J` carries the same token the pointer line
/// does.
impl serde::Serialize for SmellId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
/// Drop the rows at the indices the loader could not resolve.
///
/// The located view and the parsed config must describe the same rows in the
/// same order, because the pairing below is positional.
/// [`crate::config_model::Unresolvable::row_index`] is the row's ordinal in the source, which
/// is precisely the index to remove.
///
/// **A KEY DROP REMOVES NO ROW, and `row_index` is what says so.** The two
/// granularities used to share one `index` field, so a key dropped out of a
/// plain `[section]` carried `0` — and any section whose name matched would
/// have had its FIRST row silently filtered out of the located view here,
/// re-opening the very misalignment this function exists to close.
fn without_unresolvable<T>(
    rows: Vec<T>,
    section: &str,
    dropped: &[crate::config_model::Unresolvable],
) -> Vec<T> {
    rows.into_iter()
        .enumerate()
        .filter(|(index, _)| {
            !dropped
                .iter()
                .any(|row| row.section == section && row.row_index().is_some_and(|at| at == *index))
        })
        .map(|(_, row)| row)
        .collect()
}

/// The spans of the keys the lint locates.
///
/// A parallel view over the same TOML, deserialized with [`Spanned`] so a smell
/// can carry a line. It deliberately does **not** re-validate: [`config::parse`]
/// has already refused anything malformed, so this view only has to find where
/// the keys are, and any field it does not know about is ignored rather than
/// rejected twice.
#[derive(Debug, Deserialize)]
struct Located {
    #[serde(default)]
    protected: Option<Spanned<Vec<String>>>,
    #[serde(default)]
    unlanded: Option<Spanned<Vec<String>>>,
    #[serde(default)]
    scope: Option<Spanned<Vec<String>>>,
    #[serde(default, rename = "rule")]
    rules: Vec<LocatedRule>,
    #[serde(default, rename = "waiver")]
    waivers: Vec<LocatedWaiver>,
}

/// A rule's span, located by its `id`, plus the one column a smell reads.
///
/// `severity` is **optional here** and must stay so: a `judge` row is refused
/// that column outright ([`crate::config_model::RuleKind::permits`]), so a required
/// field made this whole view unparseable for any config carrying one — `config
/// lint` answered exit 1 with serde's "missing field severity" on a config the
/// real loader accepts. This mirror exists only to recover spans `config::parse`
/// discards, so anything it demands beyond what that loader demands is a second,
/// stricter authority on what a config may be.
#[derive(Debug, Deserialize)]
struct LocatedRule {
    id: Spanned<String>,
    #[serde(default)]
    severity: Option<RuleSeverity>,
    #[serde(default)]
    fix: Option<String>,
    #[serde(default)]
    no_fix_reason: Option<String>,
}

/// A waiver's span, located by the one field a smell has to name: the rule it
/// waives. `expires` is read as a plain string — [`config::parse`] above has
/// already refused an unparseable one, so this view never has to re-decide it.
#[derive(Debug, Deserialize)]
struct LocatedWaiver {
    rule: Spanned<String>,
    expires: String,
    #[serde(default)]
    path: Option<String>,
}

/// The dead-suppression diagnostics over the `[[waiver]]` table (CLOUD-208).
///
/// **Its own function because [`smells`] is at clippy's line ceiling** and this
/// loop is the self-contained half: it reads the waiver table, the rules those
/// waivers name, the predicate ids the bundles publish, and the date — nothing
/// else in `smells` and nothing after it. Splitting it moves no verdict and no
/// ordering, because the caller extends at the position the loop occupied and
/// the whole list is sorted afterwards anyway.
fn waiver_smells(
    text: &str,
    located: &Located,
    config: &Config,
    bundles: &[crate::policy::Bundle],
    today: crate::waiver::Date,
) -> Vec<Smell> {
    let mut found = Vec::new();
    for (waiver, parsed) in located.waivers.iter().zip(&config.waivers) {
        let at = Where::Line(line_of(text, waiver.rule.span().start));
        match config
            .rules
            .iter()
            .find(|rule| rule.id == *waiver.rule.get_ref())
        {
            // A PREDICATE ID IS A WAIVABLE NAME TOO, and reading only `rules`
            // here inverted this smell for every policy rule whose module
            // publishes an id of its own (CLOUD-1553).
            //
            // `waiver::apply` filters FINDINGS, and a policy finding carries the
            // predicate id rather than the row's. Measured on this repository:
            // `rule = "issue file same"` suppressed and was refused here,
            // while `rule = "filed-here"` was clean here and suppressed nothing —
            // so no value satisfied both halves, and the one this smell blessed
            // was the dead one. That is precisely the "exemption someone is
            // relying on" CLOUD-208 opened it to catch, produced by the catcher.
            //
            // The bundles are already in hand for the caller's set analysis, so
            // this acquires nothing: `Bundle::declared` is the module's own
            // published set, the same authority `attribute` resolves a
            // violation's id against. Reading it rather than re-deriving from the
            // module source keeps one authority over what a bundle declares.
            None if bundles
                .iter()
                .any(|bundle| bundle.declared().contains(waiver.rule.get_ref())) => {}
            // COULD-NOT-LOOK, and it is the same inversion one level down.
            //
            // The bundles are loaded by `run` and are EMPTY when a module will not
            // load — a config judged away from its own tree is the reachable case,
            // and `cli.rs`'s `repo_with_committed_config` fixtures are exactly
            // that: the committed `batten.toml` without `policy/*.rego` beside it.
            // With no bundle to ask, a predicate id is indistinguishable from a
            // typo, so reporting one would go back to refusing the spelling that
            // suppresses — the defect the arm above exists to remove.
            //
            // Narrow on purpose: it abstains only where the config DECLARES a
            // policy rule and nothing resolved, so a config with no policy rules
            // at all keeps the smell's full reach, which is the corpus CLOUD-208
            // opened it for.
            None if bundles.is_empty()
                && config
                    .rules
                    .iter()
                    .any(|rule| rule.kind == crate::config_model::RuleKind::Policy) => {}
            None => found.push(Smell {
                at: at.clone(),
                id: SmellId::WaiverNamesNoRule,
            }),
            // The rule exists and still cannot be waived: `apply` filters
            // findings, and this kind mints none (`waiver::reaches` says which,
            // and says it once — this module must not carry a second list that
            // can disagree with the filter it describes).
            //
            // Located by key rather than line, which is what carries the
            // unreachable kind alongside the waiver's identity in one pointer —
            // `host_drift` composes a `Where::Key` for the same reason. The key is
            // distinct per waiver, so two of them cannot collapse under `dedup`
            // (CLOUD-233).
            Some(rule) if !crate::waiver::reaches(rule.kind) => found.push(Smell {
                at: Where::Key(format!("{} {}", parsed.key(), rule.kind.as_str())),
                id: SmellId::WaiverUnreachableKind,
            }),
            Some(_) => {}
        }
        // The expiry is a date, and `today` is the injected input the module docs
        // in `crate::waiver` explain: the smell list for a given config is a
        // function of (bytes, date), never of when the process happened to start.
        if crate::waiver::Date::parse(&waiver.expires).is_ok_and(|expiry| expiry < today) {
            found.push(Smell {
                at,
                id: SmellId::WaiverExpired,
            });
        }
        // `path` is read but not linted: whether a glob matches anything is a
        // question about the tree, not about this file, and answering it here
        // would be the runtime diagnostic the caller's comment names.
        let _ = &waiver.path;
    }
    found
}

/// Every smell in `text`, sorted.
///
/// `base` supplies the trusted comparison when the caller named a ref; without
/// one, only the single-tree smells are computable and the base-ref class is
/// simply absent rather than silently reported as clean.
///
/// Sorted by `(at, id)` so the report is byte-stable for identical input (§6).
///
/// # Errors
///
/// Returns a [`crate::UsageError`] (→ exit `1`) when the config does not parse.
pub fn smells(
    text: &str,
    source: &str,
    base: Option<&Config>,
    today: crate::waiver::Date,
    bundles: &[crate::policy::Bundle],
) -> Result<Vec<Smell>> {
    // Parse through the real loader first, so a malformed config produces the
    // same message it would anywhere else rather than this module's own.
    let config = config::parse(text, source)?;
    let located: Located =
        toml::from_str(text).map_err(|err| config::config_error(source, text, &err))?;

    let mut found = Vec::new();

    // THE PIN HEADS THE FILE, after only `version`. A buried pin still parses
    // and is still followed — never a load error, or the engine that must read
    // it to get out of the way could not — but the file is refused here until
    // the key moves up, because its place is what keeps every load's read of it
    // to a few lines.
    if let Some(line) = crate::engine::pin_out_of_order(text) {
        found.push(Smell {
            at: Where::Line(line),
            id: SmellId::PinOutOfOrder,
        });
    }

    // A DEFERRAL WHOSE CONDITION NOW HOLDS (CLOUD-759). Reported here rather than
    // as a rule of its own because the subject IS `batten.toml` — the row is the
    // deferral — and because that makes it CLEARABLE IN THE TREE, which §5
    // requires: discharging or restating the deferral is an edit to this file,
    // where a refusal only a board action could clear would block every landing
    // on a change that cannot affect it.
    found.extend(deferral_smells(&config, source));

    // THE LOCATED VIEW IS PRUNED TO MATCH, and this is not tidying (CLOUD-1428).
    // `Located` deserializes the raw text, which still carries every row; the
    // parsed config no longer does. The two are paired BY POSITION further
    // down, so one dropped row shifts every later one — measured in review as an
    // expired waiver silently ceasing to be reported, which is exactly the class
    // this change exists to close. Filtering by the recorded index restores the
    // invariant the pairing states, using the pointer the loader already wrote
    // rather than a second derivation of it.
    let located = Located {
        rules: without_unresolvable(located.rules, "rule", &config.unresolvable),
        waivers: without_unresolvable(located.waivers, "waiver", &config.unresolvable),
        ..located
    };

    // A DROPPED ROW IS A GATE THAT IS OFF, reported here because this is the
    // verb a pipeline runs. Located by section and index rather than by line:
    // the row's own text is still in the file, but pointing INTO it would be
    // pointing at a key this build cannot name (rule 4).
    for row in &config.unresolvable {
        found.push(Smell {
            at: Where::Key(row.line()),
            id: SmellId::RowUnresolved,
        });
    }

    // A set declared and empty: the config uses the feature and the feature
    // covers nothing. Absence is not flagged — see the module docs.
    for (declared, id) in [
        (located.protected.as_ref(), SmellId::EmptyProtectedSet),
        (located.unlanded.as_ref(), SmellId::EmptyUnlandedSet),
        (located.scope.as_ref(), SmellId::EmptyScopeSet),
    ] {
        if let Some(spanned) = declared
            && spanned.get_ref().is_empty()
        {
            found.push(Smell {
                at: Where::Line(line_of(text, spanned.span().start)),
                id,
            });
        }
    }

    // A rule at `allow` is configured off (CLOUD-61): it reads as a gate in the
    // file and is not one. Legal, and occasionally deliberate — which is exactly
    // why it deserves to be named rather than left to be noticed.
    for (rule, parsed) in located.rules.iter().zip(&config.rules) {
        // An absent `severity` is a judge row, which cannot be at `allow` because
        // it cannot carry the column at all — so it is not "configured off", it is
        // a kind with no on/off axis. Reporting it here would name every judge row
        // in the file as a disabled gate.
        if rule.severity == Some(RuleSeverity::Allow) {
            found.push(Smell {
                at: Where::Line(line_of(text, rule.id.span().start)),
                id: SmellId::RuleDisabled,
            });
        }
        // THE REMEDY HALF OF §9 (CLOUD-1576). Both-keys and blank are load errors
        // already, so this sees only the two shapes a well-formed row can have.
        //
        // A kind whose permits refuse `no_fix_reason` is out of reach, and that
        // is its declaration: `shape`, `receipt` and `pipeline` rows are
        // adjudicated per mediated call and never reach the store, so a
        // remediation there is decorative by construction, and their `reason`
        // column is the remedy a refusal prints.
        let declarable = parsed.kind.permits().contains(&"no_fix_reason");
        let remedy = match (&rule.fix, &rule.no_fix_reason) {
            (None, None) if declarable => Some(SmellId::RemedyUndeclared),
            (_, Some(reason)) if !crate::remedy::classified(reason) => {
                Some(SmellId::ReasonUnclassed)
            }
            _ => None,
        };
        if let Some(id) = remedy {
            found.push(Smell {
                at: Where::Line(line_of(text, rule.id.span().start)),
                id,
            });
        }
    }

    // WHOLE-SET ANALYSIS OVER THE COMPOSED REGO SETS (CLOUD-647). Every other
    // smell in this function is a property of one row or one pair of rows; these
    // two are properties of a SET, which is the class nothing decided before.
    //
    // The bundles arrive already loaded, so this function stays a pure function
    // of its inputs — `lint::run` owns the I/O, the way it already owns reading
    // the base ref. A `smells` that loaded bundles itself would be doing
    // acquisition inside a predicate, which is the shape the fact model exists
    // to keep out.
    //
    // Located at the enabling row's `id` span, so two bundles report at two
    // lines — the property CLOUD-233's dedup bug returned through when two
    // smells shared a location.
    for bundle in bundles {
        let Some(row) = located
            .rules
            .iter()
            .find(|rule| rule.id.get_ref() == bundle.id())
        else {
            continue;
        };
        let at = Where::Line(line_of(text, row.id.span().start));
        match crate::policy::analyse(bundle) {
            // The set refuses itself: a conflict between two complete rules, or
            // a cycle. Regorus names both sites and the dependency chain, and
            // that diagnostic is pointer-shaped already — but it is the ENGINE's
            // text, so only the smell id travels here and the operator reads the
            // detail from `check`'s own refusal.
            Err(_) => found.push(Smell {
                at,
                id: SmellId::PolicySetUnresolvable,
            }),
            Ok(crate::facts::Look::Is(analysis)) => {
                // One smell per unswept module rather than one per bundle: a
                // reader fixing this needs to know how many modules are dark,
                // and a single pointer would hide the second.
                for _ in &analysis.unswept {
                    found.push(Smell {
                        at: at.clone(),
                        id: SmellId::PolicyModuleUnswept,
                    });
                }
            }
            // COULD NOT LOOK IS NOT CLEAN, and it is not a smell either. The
            // sweep did not happen, so nothing about this set has been
            // established — reporting a smell would name a defect nobody has
            // evidence for, and reporting nothing is what a caller already reads
            // as "asked and found nothing". This is the one arm that is silent
            // on purpose, and `config lint`'s exit code is unchanged by it.
            Ok(crate::facts::Look::IsNot | crate::facts::Look::CouldNotLook) => {}
        }
    }

    // The dead-suppression diagnostic (CLOUD-208), in the two shapes computable
    // from this file alone. Both are located by the waiver's `rule` span, which
    // gives two waivers of one rule distinct locations — the property that keeps
    // CLOUD-233's dedup bug from returning through a new smell.
    //
    // Deliberately NOT here: a waiver over a live rule that matches no finding.
    // That needs the rules run, and `rules::run_all` can spawn processes — putting
    // one behind `config lint` would put a spawning path behind a verb the derived
    // read-only allowlist pins as `read`. Filed rather than smuggled in.
    //
    // The located view is paired with the parsed one by position: both
    // deserialize the same `[[waiver]]` array from the same bytes, in order, so
    // index `i` is one row seen two ways. That pairing is what lets a pointer
    // reuse `Waiver::key`'s single rendering instead of re-deriving `rule` and
    // `path` into a second spelling of the same identity.
    found.extend(waiver_smells(text, &located, &config, bundles, today));

    // `judge-over-protected-unstated` used to live here (CLOUD-135). It is gone
    // with the key it asked about: protected content now refuses the whole
    // invocation, so there is no longer a question for a config to leave
    // unanswered. A smell over a decision the engine makes structurally would be
    // a lint that can never fire.

    // The base-ref class, reusing the one definition of "weakened" — and its
    // location. A weakening arrives from `trust` already carrying the key path
    // it applies to, so the conversion keeps it rather than substituting a line
    // number the working file may not have: `rule[no-todo].severity` locates a
    // lowered severity exactly, and `protected[crates/**]` locates a removed
    // entry exactly *because* a key path does not depend on the key still being
    // in the file. Keeping the key is also what makes two weakenings of one kind
    // distinct, so the `dedup` below can no longer swallow the second (CLOUD-233).
    if let Some(base) = base {
        found.extend(trust::weakenings(base, &config).into_iter().map(|w| Smell {
            at: Where::Key(w.key),
            id: SmellId::Weakening(w.kind),
        }));
    }

    found.sort();
    found.dedup();
    Ok(found)
}

/// Every policy rule the WORKING config registers, loaded from the working tree
/// in one load (CLOUD-2840): the registry, the claims and the module texts all
/// come from one source, so the cross-rule checks compare like with like. A rule
/// whose sources are absent from the tree is left unloaded
/// (`policy::Sourcing::TreeWherePresent`), and then the set has a gap: no
/// bundles are returned, so the set-level smells abstain as they do for a load
/// they could not make (`WaiverNamesNoRule`'s could-not-look arm), rather than
/// answering for a partial set.
///
/// NEVER AT `base_ref`, and not per rule either. The base ref exists for the
/// config-to-config weakening diff (`trust::weakenings`); the modules this lint
/// judges are the ones this config runs. Reading a rule's module at the base
/// judged an ADDED module not at all and a MODIFIED one by its old text, against
/// the working `[[verdict]]` table (#1276's `egress-fencing.rego` refused for a
/// verdict its new text no longer raises); mixing the two sources compared a
/// base module's claims with a tree module's. So `engine gate`, which asks this
/// verb under the pinned release, cannot pass any module, added or modified,
/// that release cannot load: the install gate calling the library, absent on main.
fn loaded_from_tree(
    dir: &Path,
    config: &crate::config_model::Config,
) -> Result<Vec<crate::policy::Bundle>> {
    let bundles = crate::policy::load_from(
        dir,
        &config.rules,
        crate::policy::Vocabulary::from(config),
        crate::policy::ModuleChecks::Run,
        None,
        crate::policy::Sourcing::TreeWherePresent,
    )?;
    let whole = config
        .rules
        .iter()
        .filter(|rule| rule.kind == crate::config_model::RuleKind::Policy)
        .all(|rule| crate::policy::sources_in_tree(dir, rule));
    Ok(if whole { bundles } else { Vec::new() })
}

/// Lint the config in `dir`, with `base_ref` naming the trusted base when the
/// caller wants the comparison smells too.
///
/// # Errors
///
/// Returns a [`crate::UsageError`] (→ exit `1`) when the working config or the
/// base-ref config cannot be read or parsed.
pub fn run(dir: &Path, base_ref: Option<&str>, today: crate::waiver::Date) -> Result<Vec<Smell>> {
    let path = dir.join(crate::config_model::CONFIG_FILE);
    // THE BASE REF IS LOADED FIRST, and the order is the contract rather than a
    // style choice (CLOUD-719). A ref this binary cannot read stays exit `1`
    // whatever the working tree looks like, so it must be asked before the
    // working file's absence can route anywhere.
    let base = base_ref
        .map(|reference| trust_pin::load_base(dir, reference, crate::config::parse_base))
        .transpose()?;
    let text = match crate::fsio::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // THE MAXIMAL WEAKENING IS A VERDICT, NOT A USAGE ERROR. Deleting
            // `batten.toml` is the most complete relaxation available, and under
            // `--config-from` it used to answer `1` — "bad config" — where §7
            // reserves `2` for the policy verdict on every surface (CLOUD-226).
            // A consumer that is not this repo's own workflow reads `1` as its
            // own mistake and moves on.
            //
            // An absent authority grants no policy, so it is compared as one
            // that declares nothing: every key the base declares reports as
            // removed, each under its own key path. That is `run_rules`'
            // treatment of the same condition, arrived at the same way
            // (CLOUD-243), and it is both true and the loudest this report can
            // be. The single-tree smells are skipped rather than faked — there
            // is no file to carry a line number, and inventing one would put a
            // location in the report that no reader could open.
            let Some(base) = base.as_ref() else {
                // No ref named: absence is still zero-config onboarding, and
                // still not this verb's business to refuse differently.
                return Err(crate::UsageError::raise(format!(
                    "no config found at {}",
                    path.display()
                )));
            };
            let mut found: Vec<Smell> =
                trust::weakenings(base, &crate::config_model::Config::declaring_nothing())
                    .into_iter()
                    .map(|w| Smell {
                        at: Where::Key(w.key),
                        id: SmellId::Weakening(w.kind),
                    })
                    .collect();
            found.sort();
            found.dedup();
            return Ok(found);
        }
        Err(err) => return Err(err.into()),
    };
    // THE BUNDLES ARE LOADED HERE, where the I/O already lives (CLOUD-647).
    // `smells` stays a pure function of its inputs; this function already owns
    // reading the working file and the base ref, so it owns this too.
    //
    // A bundle that will not LOAD is a different fault from one that will not
    // RESOLVE, and `policy::load` names it with its own message — an
    // unreadable module, an undeclared id, a colliding one, a call to a
    // function this engine does not carry. THAT MESSAGE IS THE VERDICT, never a
    // generic smell and never silence (CLOUD-2840): `engine gate` asks this verb
    // under the pinned release, and a swallowed load error passed a module the
    // pinned engine could not evaluate — `data.batten.library.read_only`
    // under v0.0.221 — so every mediated call in that tree was then refused
    // `engine-cannot-adjudicate`. A config that will not PARSE has no bundles
    // to load; `smells` refuses it below with its own message.
    let bundles = match config::parse(&text, &path.display().to_string()) {
        Err(_) => Vec::new(),
        Ok(config) => loaded_from_tree(dir, &config)?,
    };
    let found = smells(
        &text,
        &path.display().to_string(),
        base.as_ref(),
        today,
        &bundles,
    )?;
    // A MOVE IS NOT A WEAKENING (CLOUD-2789). The kinds below compare paths by
    // their spelling, so a file moved between crates reads as a path removed or
    // a glob changed although the gate covers exactly the same files. Only a
    // finding a move fully explains is dropped; one that changes what is
    // covered still reaches the owner.
    let (Some(base), Some(reference)) = (base.as_ref(), base_ref) else {
        return Ok(found);
    };
    let Ok(working) = config::parse(&text, &path.display().to_string()) else {
        return Ok(found);
    };
    let Ok(moves) = crate::git::moves_since(dir, reference) else {
        return Ok(found);
    };
    if moves.is_empty() {
        return Ok(found);
    }
    let tracked = crate::git::tracked_paths(dir).unwrap_or_default();
    Ok(found
        .into_iter()
        .filter(|smell| !explained_by_moves(smell, base, &working, &moves, &tracked))
        .collect())
}

/// Whether `smell` is a path comparison that the branch's file moves fully
/// explain (CLOUD-2789).
///
/// - `landing-path-removed` for a path that moved, whose new path the working
///   list declares: the lease reads the same file.
/// - `rule-predicate-changed` on a path-selecting column (`glob`, `sources`,
///   `*_sources`) whose old and new selectors pick EXACTLY the same tracked
///   files, each file judged by the old selector at the path it had before the
///   move ([`crate::git::unmoved`]). A widening that also covers a file the old
///   one did not is still reported: this equates, it never ranks.
fn explained_by_moves(
    smell: &Smell,
    base: &crate::config_model::Config,
    working: &crate::config_model::Config,
    moves: &std::collections::BTreeMap<String, String>,
    tracked: &std::collections::BTreeSet<String>,
) -> bool {
    let (Where::Key(key), SmellId::Weakening(kind)) = (&smell.at, &smell.id) else {
        return false;
    };
    match kind {
        trust::WeakeningKind::LandingPathRemoved => key
            .strip_prefix("lease.landing_paths[")
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|old| moves.get(old))
            .is_some_and(|new| trust::landing_paths(working).contains(new)),
        trust::WeakeningKind::RulePredicateChanged => {
            let Some((id, column)) = key
                .strip_prefix("rule[")
                .and_then(|rest| rest.split_once("]."))
            else {
                return false;
            };
            if !(column == "glob" || column == "sources" || column.ends_with("_sources")) {
                return false;
            }
            let selectors =
                |config: &crate::config_model::Config| -> Option<Vec<crate::selector::Selector>> {
                    let rule = config.rules.iter().find(|rule| rule.id == id)?;
                    let value = serde_json::to_value(rule).ok()?.get(column)?.clone();
                    let globs: Vec<String> = match value {
                        serde_json::Value::String(glob) => vec![glob],
                        serde_json::Value::Array(items) => items
                            .into_iter()
                            .map(|item| item.as_str().map(str::to_owned))
                            .collect::<Option<_>>()?,
                        _ => return None,
                    };
                    globs
                        .iter()
                        .map(|glob| crate::selector::Selector::new(glob).ok())
                        .collect()
                };
            let (Some(was), Some(now)) = (selectors(base), selectors(working)) else {
                return false;
            };
            let any = |selectors: &[crate::selector::Selector], path: &str| {
                selectors.iter().any(|selector| selector.matches(path))
            };
            tracked
                .iter()
                .all(|path| any(&was, &crate::git::unmoved(path, moves)) == any(&now, path))
        }
        _ => false,
    }
}

/// Compare the committed `[ci]` against a host ruleset payload (CLOUD-54).
///
/// The payload comes from the caller — a path, or `-` for stdin — because
/// **agents fetch, gates decide**. Deriving it here would put a credentialed
/// network call inside a gate, and a gate that can fail because a token expired
/// is not a gate.
///
/// The committed `[ci]` is read through the **resolved** config, so
/// `--config-from` applies: a branch cannot edit its own projection to agree
/// with itself.
///
/// # Errors
///
/// Returns a [`crate::UsageError`] (→ exit `1`) when the payload cannot be read
/// or is not a rules-API array, and when the config declares no `[ci]` at all —
/// the caller asked for a comparison one side cannot participate in, and
/// answering "no drift" there would be a pass over nothing.
pub fn host_drift(
    dir: &Path,
    source: &str,
    overrides: &crate::resolve::Overrides,
) -> Result<Vec<Smell>> {
    let payload = if source == "-" {
        let mut buffer = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)?;
        buffer
    } else {
        crate::fsio::read_to_string(source).map_err(|err| {
            crate::UsageError::raise(format!("cannot read host rules from {source}: {err}"))
        })?
    };
    let resolved = crate::resolve::resolve(dir, overrides)?;

    // WHICH PROJECTION IS DECIDED BY THE PAYLOAD'S SHAPE (CLOUD-380), not by a
    // flag. The branch-rules endpoint returns an ARRAY and the repository
    // endpoint an OBJECT, so the two host reads are already distinguishable, and
    // dispatching on that keeps `--host-rules` one flag answering one question:
    // "here is what the host says — does the tree agree?".
    //
    // The array arm is byte-identical to what shipped, which is what lets the
    // `[ci]` comparison keep its cases unchanged.
    // ROUTED ON A RECOGNISED KEY, not merely on being an object. A forge ERROR is
    // an object too — `{"message": "Not Found"}` — and sending it to the host arm
    // would compare an all-absent projection and find agreement, which turns a
    // failed fetch into a pass. An object this does not recognise falls through
    // to the rules arm and gets that arm's refusal, unchanged.
    let looks_like_host = serde_json::from_str::<serde_json::Value>(&payload)
        .ok()
        .and_then(|value| value.as_object().map(crate::ci::is_host_payload))
        .unwrap_or(false);
    if looks_like_host {
        let host = crate::ci::derive_host(&payload)?;
        let Some(committed) = resolved.host.as_ref() else {
            return Err(crate::UsageError::raise(format!(
                "--host-rules was handed a repository object, but {} declares no [host] table",
                crate::config_model::CONFIG_FILE
            )));
        };
        return Ok(crate::ci::host_drift(committed, &host)
            .into_iter()
            .map(|drift| Smell {
                at: Where::Key(format!("{} {}", drift.key, drift.rendered())),
                id: SmellId::Drift(drift.id),
            })
            .collect());
    }

    let host = crate::ci::derive(&payload)?;
    let Some(committed) = resolved.ci.as_ref() else {
        return Err(crate::UsageError::raise(format!(
            "--host-rules asked for a comparison, but {} declares no [ci] table",
            crate::config_model::CONFIG_FILE
        )));
    };

    Ok(crate::ci::drift(committed, &host)
        .into_iter()
        .map(|drift| Smell {
            // Located by key path rather than line: the drift is about a *value*
            // the host disagrees with, and the key plus the differing tokens is
            // what tells an author exactly what to write. `trust`'s weakenings
            // use the same location shape for the same reason.
            at: Where::Key(format!("{} {}", drift.key, drift.rendered())),
            id: SmellId::Drift(drift.id),
        })
        .collect())
}

/// Deferrals whose reversal condition the tree can now show holds (CLOUD-759).
///
/// **The pin is read from the workspace manifest, and that is one authority
/// rather than two.** The task runner's tool pin is the authority and the
/// manifest's `rust-version` is a derived copy `msrv-pin-agreement` already
/// holds to it, so the two cannot disagree without that gate firing first. This
/// reads the derived copy because it is the one a Cargo consumer resolves
/// against.
///
/// A manifest this cannot read reports NOTHING, which is the could-not-look
/// direction for a gate that adds refusals: a deferral is raised only when the
/// tree can show its condition holds.
fn deferral_smells(config: &Config, source: &str) -> Vec<Smell> {
    if config.deferrals.is_empty() {
        return Vec::new();
    }
    // Resolved BESIDE THE CONFIG, never against the process's directory: `config
    // lint` is routinely pointed at another tree, and reading `./Cargo.toml`
    // there would compare a declared deferral against whatever manifest the
    // caller happened to be standing in.
    let Some(pin) = workspace_rust_version(source) else {
        return Vec::new();
    };
    config
        .deferrals
        .iter()
        .filter(|deferral| match deferral.fact {
            crate::deferral::Fact::RustVersion => {
                crate::deferral::satisfied(&deferral.reaches, &pin)
            }
        })
        .map(|deferral| Smell {
            // POINTER, NEVER THE PROSE (rule 4): the row that owns the decision
            // and the fact that moved, never a line of the issue's reasoning.
            at: Where::Key(format!("deferral[{}].reaches", deferral.issue)),
            id: SmellId::DeferralReversed,
        })
        .collect()
}

/// The workspace `rust-version`, or `None` when the manifest cannot be read.
fn workspace_rust_version(source: &str) -> Option<String> {
    let beside = std::path::Path::new(source)
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join("Cargo.toml");
    let manifest = crate::fsio::read_to_string(beside).ok()?;
    // `toml::from_str`, never `str::parse`: the `FromStr` impl reads a single
    // VALUE and rejects a document at its first table header, so parsing a
    // manifest that way silently yields `None` and the gate reports nothing.
    let value: toml::Value = toml::from_str(&manifest).ok()?;
    value
        .get("workspace")?
        .get("package")?
        .get("rust-version")?
        .as_str()
        .map(str::to_owned)
}

/// Why one smell was admitted, or that it was not.
///
/// **Pointer-only** (rule 4): a verdict word. The question and answer live in the
/// ledger, where a reviewer reads them in the diff that carries them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// No answer on this branch admits it, for the named cause.
    Refused(Cause),
    /// A question naming it was answered with an admitting option, and the line
    /// recording that was added on this branch (CLOUD-1078).
    Asked,
}

impl Admission {
    /// The stable lowercase token (§6).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Admission::Refused(_) => "refused",
            Admission::Asked => "asked",
        }
    }

    /// Whether no answer admits the pair, whatever the cause.
    #[must_use]
    pub fn is_refused(self) -> bool {
        matches!(self, Admission::Refused(_))
    }

    /// What a verb prints in parentheses: the cause of a refusal, or `asked`
    /// (CLOUD-2505). One spelling for `config lint` and `test-replay`, so a
    /// refusal on either names the repair rather than reading as never asked.
    #[must_use]
    pub fn token(self) -> &'static str {
        match self {
            Admission::Refused(cause) => cause.as_str(),
            Admission::Asked => self.as_str(),
        }
    }
}

/// The repair line for each cause that refused a pair in `adjudicated`, once
/// per cause, prefixed with `verb` (CLOUD-2505). A cause whose remedy is to ask
/// adds nothing: the refused line already says so.
#[must_use]
pub fn remedy_lines(verb: &str, adjudicated: &[Admission]) -> Vec<String> {
    Cause::ALL
        .iter()
        .filter(|cause| adjudicated.contains(&Admission::Refused(**cause)))
        .filter_map(|cause| cause.remedy())
        .map(|remedy| format!("{verb}: {remedy}"))
        .collect()
}

token_enum! {
    /// Why the ledger did not admit a pair (CLOUD-2303).
    ///
    /// A bare refusal left "ask again" as the only remedy, so an answer already
    /// given was asked for a second time. Each cause names a different repair,
    /// and only one of them is a first question.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Cause by as_str {
        /// No question added on this branch names the pair: ask it.
        NotAsked => "not-asked",
        /// A question naming it was answered, but the answer is not a
        /// presented option whose label starts `Admit` — a declining option,
        /// or free text, which is recorded and never a selection — so it reads
        /// as no: ask again and select an `Admit` option.
        AnsweredWithoutAdmit => "answered-without-admit",
        /// The head does not begin with every base line, so nothing is
        /// admitted: restore the base lines, in order, ahead of this branch's.
        /// A repair, not a new question.
        LedgerRewritten => "ledger-rewritten",
    }
}

impl Cause {
    /// The repair this cause names when it is not a question at all, said once
    /// per run whatever the number of pairs it refused; `None` where the remedy
    /// is to ask.
    #[must_use]
    pub fn remedy(self) -> Option<String> {
        match self {
            Cause::LedgerRewritten => Some(format!(
                "{} must begin with every base line, in order; restore them ahead of \
                 this branch's lines rather than asking again",
                crate::asked::LEDGER
            )),
            Cause::NotAsked | Cause::AnsweredWithoutAdmit => None,
        }
    }
}

/// The lines `config lint` prints for an adjudicated set, in order.
///
/// Pointer plus a verdict token, never the clause's prose: a reader gets which
/// pair was admitted and on what evidence, and the reasoning stays in the
/// groomed body where a reviewer reads it in context.
///
/// A REFUSAL NAMES ITS CAUSE (CLOUD-2303). A bare refusal read as never asked,
/// so an answer already recorded was asked for again; the cause says which
/// repair applies, and a cause that is a repair rather than a question adds the
/// one line naming it ([`Cause::remedy`]).
#[must_use]
pub fn admission_lines(adjudicated: &[(Smell, Admission)]) -> Vec<String> {
    let mut lines: Vec<String> = adjudicated
        .iter()
        .map(|(smell, admission)| {
            let verdict = if admission.is_refused() {
                "refused"
            } else {
                "admitted"
            };
            format!(
                "config-lint: {verdict} {} {} ({})",
                smell.id,
                smell.at,
                admission.token()
            )
        })
        .collect();
    let admissions: Vec<Admission> = adjudicated.iter().map(|(_, a)| *a).collect();
    lines.extend(remedy_lines("config-lint", &admissions));
    lines
}

/// Adjudicate each smell against what this branch added to the asked ledger.
///
/// The pair a question must name is exactly what a reader already sees in the
/// pointer line — `<smell-id> <key>` — so there is nothing to look up and no
/// second spelling to keep in step. Each smell stands on its own evidence: one
/// admitted weakening says nothing about the next.
#[must_use]
pub fn admissions(smells: &[Smell], ledger: &crate::asked::Ledger) -> Vec<(Smell, Admission)> {
    smells
        .iter()
        .map(|smell| {
            let admission = if matches!(ledger, crate::asked::Ledger::Rewritten) {
                Admission::Refused(Cause::LedgerRewritten)
            } else {
                let entries = ledger.admitting();
                let pair = format!("{} {}", smell.id, smell.at);
                if entries.iter().any(|entry| entry.admits(&pair)) {
                    Admission::Asked
                } else if entries.iter().any(|entry| entry.names(&pair)) {
                    Admission::Refused(Cause::AnsweredWithoutAdmit)
                } else {
                    Admission::Refused(Cause::NotAsked)
                }
            };
            (smell.clone(), admission)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    use crate::waiver::Date;

    /// A fixed date, so a lint verdict never depends on when the suite ran — the
    /// point of `waiver`'s injected-date design, exercised here.
    fn today() -> Date {
        Date::parse("2026-08-10").unwrap()
    }

    fn ids(text: &str) -> Vec<&'static str> {
        smells(text, "test", None, today(), &[])
            .unwrap()
            .into_iter()
            .map(|smell| smell.id.as_str())
            .collect()
    }

    fn smell(id: impl Into<SmellId>, key: &str) -> Smell {
        Smell {
            at: Where::Key(key.to_owned()),
            id: id.into(),
        }
    }

    // CASES WRITTEN AGAINST THE STRING IDS KEEP THEIR BODIES, for the reason
    // the token consts below give: these two let a case compare a smell's id
    // to a token, and hand `smell` a token, exactly as it did when the id was a
    // `&str`. Test-only, so no caller outside a case can trade the type for a
    // string again.
    impl PartialEq<&str> for SmellId {
        fn eq(&self, token: &&str) -> bool {
            self.as_str() == *token
        }
    }

    impl From<&str> for SmellId {
        fn from(token: &str) -> Self {
            SmellId::from_token(token).expect("a case names a token the vocabulary holds")
        }
    }

    /// The two weakening ids these cases key on, spelled once.
    const WAIVER_ADDED: SmellId = SmellId::Weakening(trust::WeakeningKind::WaiverAdded);
    const PREDICATE_CHANGED: SmellId =
        SmellId::Weakening(trust::WeakeningKind::RulePredicateChanged);

    // THE TOKENS THESE CASES ASSERT, TAKEN FROM THE TYPE rather than re-typed
    // as literals.
    //
    // `ids` could return `Vec<SmellId>` and these call sites could name the
    // variant directly, which reads better. It would also rewrite the body of
    // every case that calls `ids` — cases whose assertion this change does not
    // touch — and `batten test replay` prices a rewritten body as a changed
    // expectation owing a recorded human admission. Spending ~8 of those to
    // delete one `as_str` is not a trade this change should make; the consts
    // keep those bodies byte-identical while still taking their value from the
    // type.
    const EMPTY_PROTECTED_SET: &str = SmellId::EmptyProtectedSet.as_str();
    const EMPTY_UNLANDED_SET: &str = SmellId::EmptyUnlandedSet.as_str();
    const EMPTY_SCOPE_SET: &str = SmellId::EmptyScopeSet.as_str();
    const RULE_DISABLED: &str = SmellId::RuleDisabled.as_str();
    const WAIVER_NAMES_NO_RULE: &str = SmellId::WaiverNamesNoRule.as_str();
    const WAIVER_EXPIRED: &str = SmellId::WaiverExpired.as_str();
    const WAIVER_UNREACHABLE_KIND: &str = SmellId::WaiverUnreachableKind.as_str();
    const REMEDY_UNDECLARED: &str = SmellId::RemedyUndeclared.as_str();
    const REASON_UNCLASSED: &str = SmellId::ReasonUnclassed.as_str();
    const DEFERRAL_REVERSED: &str = SmellId::DeferralReversed.as_str();

    /// A ledger holding one answer to a question naming `pair`.
    fn answered(pair: &str, answer: &str) -> crate::asked::Ledger {
        crate::asked::Ledger::Added(vec![crate::asked::Entry {
            question: format!("Admit `{pair}`?"),
            options: vec![
                crate::asked::Choice {
                    label: "Admit".to_owned(),
                    description: "the replacement gate covers it".to_owned(),
                },
                crate::asked::Choice {
                    label: "Refuse".to_owned(),
                    description: "keep the row".to_owned(),
                },
            ],
            answer: answer.to_owned(),
            at: 0,
            head: None,
        }])
    }

    /// The vocabulary is whole, invertible, and sorted by its token
    /// (CLOUD-2379).
    #[test]
    fn every_smell_id_round_trips_and_all_is_whole() {
        for id in SmellId::all() {
            assert_eq!(
                SmellId::from_token(id.as_str()),
                Some(id),
                "{id} round-trips"
            );
        }

        // THE UNIT HALF IS DERIVED FROM THE DECLARATION rather than re-typed:
        // a variant added without a `UNITS` row is unreachable from `all`, and
        // nothing else would say so.
        //
        // A tuple variant is counted APART from the units, never folded in with
        // them: it contributes a whole delegated vocabulary to `all` rather than
        // one id, so one total compared against `UNITS.len()` would be wrong by
        // however many kinds that delegate holds. Each delegate's own census
        // (`the_kind_vocabulary_is_derived_rather_than_re_typed`,
        // `every_drift_id_is_in_all`) holds its vocabulary whole; the two
        // assertions below hold the delegation itself.
        let declared = crate::testing::declared_variants(include_str!("lint.rs"), "SmellId")
            .expect("the smell id enum is declared here and closes");
        assert_eq!(
            declared.unit,
            UNITS.len(),
            "every unit variant must be in `UNITS`"
        );

        // AND EVERY DELEGATED VARIANT OWES A `chain`, which no compiler error
        // forces. `definition()`'s exhaustiveness makes a new variant name an
        // arm, but `all()` is a hand-written chain — so a third delegate added
        // without its row would compile, leave the unit count matching, and
        // mint ids `all()` never reports. `policy explain` could not resolve
        // them and the census that asserts it can would pass over a list that
        // never held them: the emitted-but-unexplainable id this type exists to
        // make impossible, returning through the type's own extension point.
        assert_eq!(
            declared.delegated, 2,
            "`Weakening` and `Drift` are the delegates; a third owes `all` a `chain`"
        );
        assert_eq!(
            SmellId::all().count(),
            UNITS.len() + trust::WeakeningKind::ALL.len() + crate::ci::DriftId::ALL.len(),
            "`all` reports every unit variant and each delegate's whole vocabulary"
        );

        // §6: THE SORT ORDER IS `as_str` ORDER, never the declaration order a
        // derive would give. `Smell` derives `Ord` and `config lint` sorts its
        // findings, so a derived order would reorder two smells at one location.
        //
        // ASSERTED ON A PAIR THAT DISAGREES, never by sorting `all` two ways:
        // `Ord::cmp` IS `as_str().cmp(…)`, so sorting by the one and by the
        // other is the same comparator over the same input and proves nothing
        // whatever the implementation does. `StrictnessLowered` is declared
        // before `PromotionDisabled` and its token sorts after, so this
        // comparison inverts the moment the hand-written `Ord` is replaced by a
        // derive — which is the only way the property can be lost.
        assert!(
            SmellId::Weakening(trust::WeakeningKind::StrictnessLowered)
                > SmellId::Weakening(trust::WeakeningKind::PromotionDisabled),
            "`Ord` is `as_str` order, not declaration order"
        );

        let tokens: Vec<&str> = SmellId::all().map(SmellId::as_str).collect();
        crate::testing::assert_distinct_nonempty("smell id tokens", &tokens);

        // AND EVERY ID EXPLAINS SOMETHING. `policy explain` exits 0 on a
        // section it printed, so the census over the binary passes just as
        // happily on an empty sentence — an id that resolves and says nothing
        // is this row's defect wearing a different coat. `mutate` found it:
        // `SmellId::definition` replaced with `""` and with `"xyzzy"` both
        // survived until this. Distinct, because one constant sentence for
        // every id is non-empty and explains no more than none.
        let definitions: Vec<&str> = SmellId::all().map(SmellId::definition).collect();
        crate::testing::assert_distinct_nonempty("smell id definitions", &definitions);
    }

    /// A rule declaring neither remedy key, and one whose reason names no class
    /// (CLOUD-1576).
    ///
    /// **Held here as well as in `tests/it/fix_declared.rs`, and the
    /// duplication is the point.** `mutate` selects cases for the file it
    /// mutated, so the integration tier — which asserts exactly these two ids —
    /// killed neither of the two mutants that replace these arms with `None`.
    /// A gate whose only witness sits in another file reports coverage this
    /// sweep cannot see.
    #[test]
    fn a_rule_declaring_no_remedy_and_an_unclassed_reason_are_each_a_smell() {
        const FORBID: &str = "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\n\
                              glob = \"**/*.rs\"\npattern = \"TODO\"\nseverity = \"deny\"\n\
                              scope = \"tree\"\n";
        assert!(
            ids(FORBID).contains(&"remedy-undeclared"),
            "a row declaring neither `fix` nor `no_fix_reason` is named"
        );

        let unclassed = format!("{FORBID}no_fix_reason = \"delete the literal\"\n");
        let found = ids(&unclassed);
        assert!(
            found.contains(&"fix-reason-unclassed"),
            "a reason naming no class is named: {found:?}"
        );
        assert!(
            !found.contains(&"remedy-undeclared"),
            "and declaring one key answers the other smell: {found:?}"
        );

        // Anti-vacuity: a well-formed reason raises neither, so the two
        // assertions above are about the rows and not about every config.
        let classed =
            format!("{FORBID}no_fix_reason = \"class 2 (a codemod verb): delete the literal\"\n");
        let clean = ids(&classed);
        assert!(!clean.contains(&"fix-reason-unclassed"), "{clean:?}");
        assert!(!clean.contains(&"remedy-undeclared"), "{clean:?}");
    }

    /// A deferral whose reversal condition the pin already meets is named
    /// (CLOUD-759).
    ///
    /// The source is resolved BESIDE the config, so it points at this
    /// repository's own root — where the workspace manifest `deferral_smells`
    /// reads actually is. `reaches = "1.0"` is below any pin this tree could
    /// carry, so the condition holds without the case depending on the pin's
    /// current value.
    #[test]
    fn a_deferral_its_condition_has_reached_is_a_smell() {
        let beside_the_workspace_manifest =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../batten.toml");
        let text = "version = 1\n\n[[deferral]]\nissue = \"CLOUD-1\"\nfact = \"rust-version\"\n\
                    reaches = \"1.0\"\nreason = \"the pin is what reverses it\"\n";
        let found = smells(text, beside_the_workspace_manifest, None, today(), &[]).unwrap();
        let ids: Vec<&str> = found.iter().map(|smell| smell.id.as_str()).collect();
        assert!(ids.contains(&"deferral-reversible"), "got: {ids:?}");

        // Anti-vacuity: a condition the pin has NOT reached stays silent, so
        // the assertion above is about the comparison rather than about any
        // declared deferral.
        let unreached = text.replace("reaches = \"1.0\"", "reaches = \"99.0\"");
        let quiet = smells(
            &unreached,
            beside_the_workspace_manifest,
            None,
            today(),
            &[],
        )
        .unwrap();
        assert!(quiet.is_empty(), "got: {quiet:?}");
    }

    /// [`run`] reads the config beside it and reports what [`smells`] found.
    ///
    /// The I/O half has no other witness in this file: `smells` is pure and
    /// every case above calls it directly, so a `run` that returned nothing
    /// survived the sweep while the whole verb was dead.
    #[test]
    fn run_reports_the_smells_of_the_config_it_reads() {
        let dir = crate::scratch::scratch("lint-run").join("tree");
        std::fs::create_dir_all(&dir).expect("the fixture directory");
        std::fs::write(
            dir.join(crate::config_model::CONFIG_FILE),
            "version = 1\nprotected = []\n",
        )
        .expect("the fixture config");

        let found = run(&dir, None, today()).expect("the config is readable");
        let ids: Vec<&str> = found.iter().map(|smell| smell.id.as_str()).collect();
        assert_eq!(ids, vec!["empty-protected-set"]);

        // Anti-vacuity: a config with nothing to say reports nothing, so the
        // assertion above is not "anything non-empty".
        std::fs::write(dir.join(crate::config_model::CONFIG_FILE), "version = 1\n")
            .expect("a clean config");
        assert!(run(&dir, None, today()).expect("still readable").is_empty());
    }

    /// [`host_drift`] reads the payload beside the config and reports what the
    /// two disagree about (CLOUD-380).
    ///
    /// Its other witnesses are `ci::drift`'s unit cases, which never reach this
    /// function, and the integration tier, which the sweep does not select for
    /// this file — so the whole verb returning `Ok(vec![])` survived.
    #[test]
    fn host_drift_reports_what_the_committed_projection_and_the_host_disagree_about() {
        const RULES: &str = include_str!("../tests/fixtures/ci/rules-required-checks.json");

        let dir = crate::scratch::scratch("lint-host-drift").join("tree");
        std::fs::create_dir_all(&dir).expect("the fixture directory");
        let payload = dir.join("rules.json");
        std::fs::write(&payload, RULES).expect("the fixture payload");
        // A projection claiming a check the host's ruleset does not require.
        std::fs::write(
            dir.join(crate::config_model::CONFIG_FILE),
            "version = 1\n\n[ci]\nrequired_checks = [\"a-check-the-host-never-heard-of\"]\n",
        )
        .expect("the fixture config");

        let overrides = crate::resolve::Overrides::default();
        let found = host_drift(&dir, &payload.display().to_string(), &overrides)
            .expect("the payload and the config are both readable");
        let ids: Vec<&str> = found.iter().map(|smell| smell.id.as_str()).collect();
        assert_eq!(ids, vec!["ci-required-checks-drift"], "got: {found:?}");

        // Anti-vacuity: a projection naming exactly what the ruleset requires
        // reports nothing, so the assertion above is about the comparison.
        std::fs::write(
            dir.join(crate::config_model::CONFIG_FILE),
            "version = 1\n\n[ci]\nrequired_checks = [\"final\"]\n",
        )
        .expect("the agreeing config");
        let agreed =
            host_drift(&dir, &payload.display().to_string(), &overrides).expect("still readable");
        assert!(agreed.is_empty(), "got: {agreed:?}");
    }

    #[test]
    fn nothing_asked_refuses_whatever_a_commit_says() {
        // THE #962 SHAPE. A trailer is no longer an input at all, so the only
        // way to state this case is a branch that asked nothing.
        let found = [smell(WAIVER_ADDED, "waiver[x]")];
        let admitted = admissions(&found, &crate::asked::Ledger::Added(Vec::new()));
        assert_eq!(admitted[0].1, Admission::Refused(Cause::NotAsked));
    }

    #[test]
    fn an_admitting_answer_naming_the_pair_admits_it() {
        let found = [smell(WAIVER_ADDED, "waiver[x]")];
        let admitted = admissions(&found, &answered("waiver-added waiver[x]", "Admit"));
        assert_eq!(admitted[0].1, Admission::Asked);
    }

    #[test]
    fn a_refusing_answer_admits_nothing() {
        let found = [smell(WAIVER_ADDED, "waiver[x]")];
        let admitted = admissions(&found, &answered("waiver-added waiver[x]", "Refuse"));
        assert_eq!(
            admitted[0].1,
            Admission::Refused(Cause::AnsweredWithoutAdmit)
        );
    }

    #[test]
    fn a_non_admit_label_is_named_not_reasked() {
        // THE CLOUD-2251 SHAPE. "Yes, override" meant yes to the human who
        // picked it, and the ledger reads it as no; the refusal must say so,
        // since a bare `refused` reads as never asked and gets asked again.
        let found = [smell("rule-predicate-changed", "rule[r].tools")];
        let ledger = crate::asked::Ledger::Added(vec![crate::asked::Entry {
            question: "Override `rule-predicate-changed rule[r].tools`?".to_owned(),
            options: vec![crate::asked::Choice {
                label: "Yes, override".to_owned(),
                description: "the replacement gate covers it".to_owned(),
            }],
            answer: "Yes, override".to_owned(),
            at: 0,
            head: None,
        }]);
        let admitted = admissions(&found, &ledger);
        assert_eq!(
            admitted[0].1,
            Admission::Refused(Cause::AnsweredWithoutAdmit)
        );
    }

    #[test]
    fn an_answer_is_keyed_to_the_smell_and_the_key_together() {
        // Answering one weakening must not licence another of its kind.
        let found = [smell(WAIVER_ADDED, "waiver[x]")];
        let admitted = admissions(&found, &answered("waiver-added waiver[y]", "Admit"));
        assert_eq!(admitted[0].1, Admission::Refused(Cause::NotAsked));
    }

    #[test]
    fn a_rewritten_ledger_admits_nothing() {
        let found = [smell(WAIVER_ADDED, "waiver[x]")];
        let admitted = admissions(&found, &crate::asked::Ledger::Rewritten);
        assert_eq!(admitted[0].1, Admission::Refused(Cause::LedgerRewritten));
    }

    #[test]
    fn a_rewritten_ledger_names_its_cause() {
        // A union merge that put the branch's lines ahead of the base's: every
        // pair is refused for the ORDER, never as unasked, so the repair is
        // restoring the base lines rather than asking each pair again.
        let found = [
            smell("waiver-added", "waiver[x]"),
            smell("rule-predicate-changed", "rule[r].tools"),
        ];
        let admitted = admissions(&found, &crate::asked::Ledger::Rewritten);
        assert!(
            admitted
                .iter()
                .all(|(_, admission)| *admission == Admission::Refused(Cause::LedgerRewritten)),
            "{admitted:?}"
        );
        assert_eq!(
            Cause::LedgerRewritten.as_str(),
            "ledger-rewritten",
            "the token the refused line prints"
        );
    }

    #[test]
    fn each_pair_prints_its_verdict_and_only_a_rewrite_names_the_repair() {
        let found = [
            smell("waiver-added", "waiver[x]"),
            smell("rule-predicate-changed", "rule[r].tools"),
        ];
        let answered = admission_lines(&admissions(
            &found,
            &answered("waiver-added waiver[x]", "Admit"),
        ));
        assert_eq!(
            answered,
            [
                "config-lint: admitted waiver-added waiver[x] (asked)",
                "config-lint: refused rule-predicate-changed rule[r].tools (not-asked)",
            ],
            "no repair line: the ledger was not rewritten"
        );

        let rewritten = admission_lines(&admissions(&found[..1], &crate::asked::Ledger::Rewritten));
        assert_eq!(
            rewritten,
            [
                "config-lint: refused waiver-added waiver[x] (ledger-rewritten)".to_owned(),
                format!(
                    "config-lint: {} must begin with every base line, in order; restore \
                     them ahead of this branch's lines rather than asking again",
                    crate::asked::LEDGER
                ),
            ]
        );
    }

    #[test]
    fn one_unadmitted_smell_leaves_the_others_admitted() {
        // Each smell is adjudicated on its own evidence; the caller decides the
        // verdict over the set. Collapsing them here would make one unasked
        // weakening hide which of the others were answered.
        let found = [
            smell(WAIVER_ADDED, "waiver[x]"),
            smell(PREDICATE_CHANGED, "rule[r].tools"),
        ];
        let admitted = admissions(&found, &answered("waiver-added waiver[x]", "Admit"));
        assert_eq!(admitted[0].1, Admission::Asked);
        assert_eq!(admitted[1].1, Admission::Refused(Cause::NotAsked));
    }

    #[test]
    fn a_clean_config_has_no_smells() {
        let text = "version = 1\nprotected = [\"a\"]\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n";
        assert!(ids(text).is_empty());
    }

    #[test]
    fn a_declared_but_empty_protected_set_is_a_smell() {
        assert_eq!(
            ids("version = 1\nprotected = []\n"),
            vec![EMPTY_PROTECTED_SET]
        );
    }

    #[test]
    fn an_absent_protected_set_is_not_a_smell() {
        // Absent means "this repository does not use the feature". Flagging it
        // would fire on every minimal config, which is how a lint teaches people
        // to ignore it.
        assert!(ids("version = 1\n").is_empty());
    }

    #[test]
    fn an_empty_scope_or_unlanded_set_is_a_smell_too() {
        assert_eq!(ids("version = 1\nscope = []\n"), vec![EMPTY_SCOPE_SET]);
        assert_eq!(
            ids("version = 1\nunlanded = []\n"),
            vec![EMPTY_UNLANDED_SET]
        );
    }

    #[test]
    fn a_rule_switched_off_is_a_smell() {
        let text = "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"allow\"\nno_fix_reason = \"class 3 (x): y\"\n";
        assert_eq!(ids(text), vec![RULE_DISABLED]);
    }

    #[test]
    fn a_smell_carries_the_line_its_key_sits_on() {
        let text = "version = 1\n\nprotected = []\n";
        let found = smells(text, "test", None, today(), &[]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].at,
            Where::Line(3),
            "the line the key is written on"
        );
        assert_eq!(found[0].line_text(), "batten.toml:3 empty-protected-set");
    }

    #[test]
    fn base_ref_smells_reuse_the_one_weakening_definition() {
        let base = config::parse(
            "version = 1\nprotected = [\"a\"]\nstrictness = \"strict\"\n",
            "base",
        )
        .unwrap();
        let found = smells("version = 1\n", "test", Some(&base), today(), &[]).unwrap();
        let ids: Vec<&str> = found.iter().map(|smell| smell.id.as_str()).collect();
        assert!(ids.contains(&"protected-removed"), "got: {ids:?}");
        assert!(ids.contains(&"strictness-lowered"), "got: {ids:?}");
    }

    #[test]
    fn each_weakening_keeps_the_key_trust_located_it_by() {
        // The pointer half of CLOUD-233: a weakening arrives already located, and
        // the conversion must not trade that key for a line number the working
        // file may not even have. `batten.toml:0` pointed nowhere.
        let base = config::parse("version = 1\nprotected = [\"a\"]\n", "base").unwrap();
        let found = smells("version = 1\n", "test", Some(&base), today(), &[]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].at, Where::Key("protected[a]".to_owned()));
        assert_eq!(
            found[0].line_text(),
            "batten.toml:protected[a] protected-removed"
        );
    }

    /// Fails by: a glob widened only to follow a moved file still charged as a
    /// weakening, or a glob that ALSO covers a file the old one did not, or
    /// stops covering one, dropped as a move.
    #[test]
    fn a_glob_that_only_follows_a_move_is_not_a_weakening() {
        let rule = |glob: &str| {
            format!(
                "version = 1\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"{glob}\"\npattern = \"x\"\nseverity = \"deny\"\nscope = \"tree\"\n"
            )
        };
        let base = config::parse(&rule("crates/a/src/**/*.rs"), "base").unwrap();
        let moves = std::collections::BTreeMap::from([(
            "crates/a/src/x.rs".to_owned(),
            "crates/b/src/x.rs".to_owned(),
        )]);
        let tracked: std::collections::BTreeSet<String> = [
            "crates/a/src/kept.rs",
            "crates/b/src/x.rs",
            "crates/b/src/new.rs",
            "crates/c/src/other.rs",
            "docs.md",
        ]
        .map(str::to_owned)
        .into();
        let judged = |glob: &str| {
            let working = config::parse(&rule(glob), "test").unwrap();
            let found = smells(&rule(glob), "test", Some(&base), today(), &[]).unwrap();
            let changed = found
                .iter()
                .find(|smell| smell.id.as_str() == "rule-predicate-changed")
                .unwrap_or_else(|| panic!("{glob}: the spelling did change"));
            explained_by_moves(changed, &base, &working, &moves, &tracked)
        };
        assert!(
            judged("crates/{a,b}/src/**/*.rs"),
            "follows the move exactly"
        );
        assert!(
            !judged("crates/**/*.rs"),
            "also covers crates/c/src/other.rs"
        );
        assert!(
            !judged("crates/b/src/**/*.rs"),
            "drops crates/a/src/kept.rs"
        );
        assert!(
            !judged("{crates/{a,b}/src/**/*.rs,*.md}"),
            "also covers docs.md"
        );
    }

    /// Fails by: an array-valued selector column (`sources`) read as no
    /// selector at all, so a list that only follows a move is still charged.
    #[test]
    fn a_sources_list_that_only_follows_a_move_is_not_a_weakening() {
        let rule = |sources: &str| {
            format!(
                "version = 1\n[[rule]]\nid = \"r\"\nkind = \"policy\"\nscope = \"tree\"\n\
                 sources = {sources}\nbundle = \"policy/set\"\nseverity = \"deny\"\n\
                 no_fix_reason = \"class 3 (x): y\"\n"
            )
        };
        let base = config::parse(&rule("[\"crates/a/src/**/*.rs\"]"), "base").unwrap();
        let working = config::parse(&rule("[\"crates/{a,b}/src/**/*.rs\"]"), "test").unwrap();
        let moves = std::collections::BTreeMap::from([(
            "crates/a/src/x.rs".to_owned(),
            "crates/b/src/x.rs".to_owned(),
        )]);
        let tracked: std::collections::BTreeSet<String> =
            ["crates/a/src/kept.rs", "crates/b/src/x.rs", "docs.md"]
                .map(str::to_owned)
                .into();
        let changed = smell(
            SmellId::Weakening(trust::WeakeningKind::RulePredicateChanged),
            "rule[r].sources",
        );
        assert!(explained_by_moves(
            &changed, &base, &working, &moves, &tracked
        ));
    }

    /// Fails by: `run`'s move filter inverted, keeping only the findings a
    /// move explains and dropping every other one.
    #[test]
    fn run_drops_only_the_findings_a_move_explains() {
        let dir = crate::scratch::scratch("lint-run-moves");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let rule = |glob: &str, extra: &str| {
            format!(
                "version = 1\n{extra}[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"{glob}\"\n\
                 pattern = \"x\"\nseverity = \"deny\"\nscope = \"tree\"\n\
                 no_fix_reason = \"class 3 (x): y\"\n"
            )
        };
        let config = crate::config_model::CONFIG_FILE;
        std::fs::create_dir_all(dir.join("crates/a/src")).unwrap();
        std::fs::create_dir_all(dir.join("crates/b/src")).unwrap();
        std::fs::write(dir.join(config), rule("crates/a/src/**/*.rs", "")).unwrap();
        std::fs::write(dir.join("crates/a/src/x.rs"), "x").unwrap();
        std::fs::write(dir.join("crates/a/src/kept.rs"), "k").unwrap();
        let paths = |list: &[&str]| list.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
        crate::gitwrite::commit_paths(
            &dir,
            &paths(&[config, "crates/a/src/x.rs", "crates/a/src/kept.rs"]),
            "base",
        )
        .unwrap();
        std::fs::remove_file(dir.join("crates/a/src/x.rs")).unwrap();
        std::fs::write(dir.join("crates/b/src/x.rs"), "x").unwrap();
        std::fs::write(
            dir.join(config),
            rule("crates/{a,b}/src/**/*.rs", "protected = []\n"),
        )
        .unwrap();
        crate::gitwrite::commit_paths(
            &dir,
            &paths(&[config, "crates/b/src/x.rs", "crates/a/src/kept.rs"]),
            "move",
        )
        .unwrap();
        let found = run(&dir, Some("HEAD~1"), today()).unwrap();
        let ids: Vec<&str> = found.iter().map(|smell| smell.id.as_str()).collect();
        assert!(ids.contains(&EMPTY_PROTECTED_SET), "{ids:?}");
        assert!(!ids.contains(&"rule-predicate-changed"), "{ids:?}");
    }

    /// Fails by: a landing path dropped only because its file moved, to a path
    /// the working list declares, still charged as a weakening; or one moved
    /// somewhere the list does not declare dropped as a move.
    #[test]
    fn a_landing_path_that_only_follows_a_move_is_not_a_weakening() {
        let lease = |paths: &str| format!("version = 1\n[lease]\nlanding_paths = [{paths}]\n");
        let base = config::parse(&lease("\"a.sh\", \"b.rs\""), "base").unwrap();
        let tracked = std::collections::BTreeSet::new();
        let judged = |paths: &str, to: &str| {
            let moves = std::collections::BTreeMap::from([("b.rs".to_owned(), to.to_owned())]);
            let working = config::parse(&lease(paths), "test").unwrap();
            let found = smells(&lease(paths), "test", Some(&base), today(), &[]).unwrap();
            let removed = found
                .iter()
                .find(|smell| smell.id.as_str() == "landing-path-removed")
                .unwrap_or_else(|| panic!("{paths}: b.rs was dropped"));
            explained_by_moves(removed, &base, &working, &moves, &tracked)
        };
        assert!(judged("\"a.sh\", \"c.rs\"", "c.rs"), "follows the move");
        assert!(!judged("\"a.sh\"", "c.rs"), "the new path is not declared");
    }

    #[test]
    fn two_weakenings_of_one_kind_both_survive_dedup() {
        // The counting half of CLOUD-233, and the assertion whose absence let the
        // defect ship: `Smell` identity used to be `(line, id)` with every
        // weakening given line 0, so two rules lowered in one edit compared equal
        // and `dedup` discarded the second. The verb then reported one smell for
        // two weakenings — the more a config was weakened, the more was swallowed.
        let rule = |id: &str, severity: &str| {
            format!(
                "[[rule]]\nid = \"{id}\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"{severity}\"\nscope = \"tree\"\n"
            )
        };
        let base = config::parse(
            &format!(
                "version = 1\n{}{}",
                rule("one", "deny"),
                rule("two", "deny")
            ),
            "base",
        )
        .unwrap();
        let working = format!(
            "version = 1\n{}{}",
            rule("one", "warn"),
            rule("two", "warn")
        );
        let found = smells(&working, "test", Some(&base), today(), &[]).unwrap();
        let lowered: Vec<&Smell> = found
            .iter()
            .filter(|smell| smell.id == SmellId::Weakening(trust::WeakeningKind::SeverityLowered))
            .collect();
        assert_eq!(lowered.len(), 2, "both lowerings survive: {found:?}");
        assert_eq!(
            lowered
                .iter()
                .map(|smell| smell.line_text())
                .collect::<Vec<_>>(),
            vec![
                "batten.toml:rule[one].severity severity-lowered",
                "batten.toml:rule[two].severity severity-lowered",
            ]
        );
    }

    #[test]
    fn without_a_base_ref_the_comparison_smells_are_absent_not_clean() {
        // The distinction that keeps the lint honest: a run with no base ref
        // simply cannot answer the comparison question, and must not report a
        // clean answer to it.
        let text = "version = 1\n";
        assert!(smells(text, "test", None, today(), &[]).unwrap().is_empty());
    }

    #[test]
    fn the_report_is_sorted_and_so_byte_stable() {
        let text = "version = 1\nunlanded = []\nscope = []\nprotected = []\n";
        let found = smells(text, "test", None, today(), &[]).unwrap();
        let mut sorted = found.clone();
        sorted.sort();
        assert_eq!(found, sorted);
    }

    /// A config with one live rule, plus whatever waiver rows the case needs.
    fn with_waivers(waivers: &str) -> String {
        format!(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n\
             pattern = \"x\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n{waivers}"
        )
    }

    fn waiver_row(rule: &str, expires: &str) -> String {
        format!("\n[[waiver]]\nrule = \"{rule}\"\nreason = \"tracked\"\nexpires = \"{expires}\"\n")
    }

    #[test]
    fn a_waiver_naming_no_declared_rule_is_a_smell() {
        // The dead-suppression case computable from this file alone: it reads as
        // an exemption someone relies on and suppresses nothing.
        let text = with_waivers(&waiver_row("typo", "2099-01-01"));
        assert_eq!(ids(&text), vec![WAIVER_NAMES_NO_RULE]);
        // And the live rule's own waiver is not a smell.
        let clean = with_waivers(&waiver_row("r", "2099-01-01"));
        assert!(ids(&clean).is_empty());
    }

    #[test]
    fn a_lapsed_waiver_is_a_smell_and_the_date_is_the_input() {
        let text = with_waivers(&waiver_row("r", "2026-08-09"));
        assert_eq!(ids(&text), vec![WAIVER_EXPIRED]);
        // The same bytes, judged on a date before the expiry, are clean — which is
        // §6 holding with a clock in the design: the verdict is a function of
        // (bytes, date) and of nothing else.
        let earlier = smells(&text, "test", None, Date::parse("2026-01-01").unwrap(), &[]).unwrap();
        assert!(earlier.is_empty());
    }

    #[test]
    fn the_waiver_pointer_names_the_line_the_rule_key_sits_on() {
        let text = with_waivers(&waiver_row("typo", "2099-01-01"));
        let found = smells(&text, "test", None, today(), &[]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line_text(), "batten.toml:12 waiver-names-no-rule");
        assert!(
            !found[0].line_text().contains("tracked"),
            "the pointer must never carry the justification text"
        );
    }

    #[test]
    fn two_dead_waivers_of_one_kind_both_survive_dedup() {
        // CLOUD-233's bug, in the shape a new smell could reintroduce it: two
        // waivers of one kind must be located distinctly or `dedup` eats the
        // second, and "the more a config was weakened, the more was swallowed".
        let text = with_waivers(&format!(
            "{}{}",
            waiver_row("typo-one", "2099-01-01"),
            waiver_row("typo-two", "2099-01-01")
        ));
        assert_eq!(
            ids(&text),
            vec![WAIVER_NAMES_NO_RULE, WAIVER_NAMES_NO_RULE],
            "both must be reported, at their own lines"
        );
    }

    #[test]
    fn one_waiver_can_carry_both_smells() {
        // Dead in two ways at once, and each is separately actionable — reporting
        // only the first would hide the other after a fix.
        let text = with_waivers(&waiver_row("typo", "2020-01-01"));
        let mut found = ids(&text);
        found.sort_unstable();
        assert_eq!(found, vec![WAIVER_EXPIRED, WAIVER_NAMES_NO_RULE]);
    }

    /// A config declaring one `judge` rule, plus whatever waiver rows follow.
    ///
    /// `judge` is the one kind left outside [`crate::waiver::reaches`] since
    /// CLOUD-610, so it is the only fixture this smell can be exercised with. It
    /// reads no `severity` — a judge row is refused that column, which is exactly
    /// why it can decide nothing and why a waiver over it suppresses nothing.
    fn with_judge_rule(waivers: &str) -> String {
        format!(
            "version = 1\n\n[[rule]]\nid = \"intentional\"\nkind = \"judge\"\n\
             glob = \"**/*.rs\"\ncriteria = \"does this read as intentional\"\n\
             tier = \"advisory\"\nno_fix_reason = \"class 3 (a person's answer): answered by a person\"\n{waivers}"
        )
    }

    /// A config declaring one `shape` rule, plus whatever waiver rows follow.
    ///
    /// A shape row reads no `glob` — it matches a mediated command line — so it
    /// is spelled out rather than reusing [`with_waivers`]'s forbid row.
    fn with_shape_rule(waivers: &str) -> String {
        format!(
            "version = 1\n\n[[rule]]\nid = \"no-merge\"\nkind = \"shape\"\n\
             scope = \"mediated_call\"\npattern = \"gh pr merge\"\n\
             reason = \"land by fast-forward\"\nseverity = \"deny\"\n{waivers}"
        )
    }

    #[test]
    fn a_waiver_over_a_kind_that_can_decide_nothing_is_a_smell() {
        // The rule exists and the expiry is live, so neither sibling smell fires
        // — and the waiver still suppresses nothing, because a judge row mints no
        // finding for `apply` to filter and renders no `Decision` for the hook to
        // suppress.
        let text = with_judge_rule(&waiver_row("intentional", "2099-01-01"));
        assert_eq!(ids(&text), vec![WAIVER_UNREACHABLE_KIND]);
    }

    #[test]
    fn the_unreachable_pointer_names_the_waiver_and_the_kind() {
        let text = with_judge_rule(&waiver_row("intentional", "2099-01-01"));
        let found = smells(&text, "test", None, today(), &[]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].line_text(),
            "batten.toml:waiver[intentional] judge waiver-unreachable-kind"
        );
        assert!(
            !found[0].line_text().contains("tracked"),
            "the pointer must never carry the justification text"
        );
        assert!(
            !found[0].line_text().contains("intentional\""),
            "nor the criteria the waived rule judges by"
        );
    }

    #[test]
    fn a_waiver_over_a_reachable_kind_is_not_the_smell() {
        // The half that keeps the lint worth reading: it must not fire on every
        // waiver in the file. `forbid` mints findings, so its waiver is live.
        let text = with_waivers(&waiver_row("r", "2099-01-01"));
        assert!(ids(&text).is_empty());
    }

    #[test]
    fn a_waiver_over_a_mediated_kind_stopped_being_the_smell_with_cloud_610() {
        // The retirement CLOUD-610 bought, asserted rather than assumed: the flip
        // is one line in `waiver::reaches` and this is the surface that proves the
        // set was READ from there and not restated here. A `shape` row is now
        // waivable, because `hook::adjudicate` consults the same table.
        let text = with_shape_rule(&waiver_row("no-merge", "2099-01-01"));
        assert!(ids(&text).is_empty());
    }

    #[test]
    fn a_narrowed_and_a_whole_rule_waiver_of_one_kind_both_survive_dedup() {
        // CLOUD-233's shape again: two waivers of ONE rule are located by the
        // same line, so a line-keyed pointer would collapse them. The waiver key
        // distinguishes them by the path they narrow to.
        let text = with_judge_rule(&format!(
            "{}\n[[waiver]]\nrule = \"intentional\"\nreason = \"tracked\"\n\
             expires = \"2099-01-01\"\npath = \"vendor/**\"\n",
            waiver_row("intentional", "2099-01-01")
        ));
        let found = smells(&text, "test", None, today(), &[]).unwrap();
        assert_eq!(
            found.iter().map(Smell::line_text).collect::<Vec<_>>(),
            vec![
                "batten.toml:waiver[intentional] judge waiver-unreachable-kind",
                "batten.toml:waiver[intentional][vendor/**] judge waiver-unreachable-kind",
            ]
        );
    }

    #[test]
    fn an_unreachable_waiver_that_also_lapsed_carries_both_smells() {
        // Separately actionable, and reported separately: fixing the expiry must
        // not hide the fact that the row could never have applied.
        let text = with_judge_rule(&waiver_row("intentional", "2020-01-01"));
        let mut found = ids(&text);
        found.sort_unstable();
        assert_eq!(found, vec![WAIVER_EXPIRED, WAIVER_UNREACHABLE_KIND]);
    }

    #[test]
    fn adding_a_waiver_reaches_the_lint_as_a_base_ref_weakening() {
        // The added-direction weakening arrives through the one definition of
        // "weakened" rather than a second copy in this module.
        let base = config::parse(&with_waivers(""), "base").unwrap();
        let working = with_waivers(&waiver_row("r", "2099-01-01"));
        let found = smells(&working, "test", Some(&base), today(), &[]).unwrap();
        let ids: Vec<&str> = found.iter().map(|smell| smell.id.as_str()).collect();
        assert!(ids.contains(&"waiver-added"), "got: {ids:?}");
    }

    #[test]
    fn a_malformed_config_is_a_usage_error() {
        let err = smells("version = 1\nnot toml\n", "test", None, today(), &[]).unwrap_err();
        assert!(err.downcast_ref::<crate::UsageError>().is_some());
    }

    /// Fails by: a drop from another section, a key drop, or a row at another
    /// index removing a row here, so the positional pairing slips.
    #[test]
    fn only_this_sections_dropped_rows_leave_the_located_view() {
        let row = |section: &str, index: usize| crate::config_model::Unresolvable {
            section: section.to_owned(),
            unit: crate::config_model::Unit::Row { id: None, index },
        };
        let dropped = [
            row("rule", 1),
            row("waiver", 0),
            crate::config_model::Unresolvable {
                section: "rule".to_owned(),
                unit: crate::config_model::Unit::Key("x".to_owned()),
            },
        ];
        assert_eq!(
            without_unresolvable(vec!["a", "b", "c"], "rule", &dropped),
            ["a", "c"]
        );
    }

    #[test]
    fn a_waiver_expiring_today_has_not_lapsed() {
        assert!(ids(&with_waivers(&waiver_row("r", "2026-08-10"))).is_empty());
    }

    /// Fails by: a remedy-less rule, or an unclassed reason, not named.
    #[test]
    fn a_rule_owes_a_declared_and_classed_remedy() {
        let rule = |remedy: &str| {
            format!(
                "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n\
                 pattern = \"x\"\nseverity = \"deny\"\n{remedy}"
            )
        };
        assert_eq!(ids(&rule("")), vec![REMEDY_UNDECLARED]);
        assert_eq!(
            ids(&rule("no_fix_reason = \"nobody knows\"\n")),
            vec![REASON_UNCLASSED]
        );
        assert!(ids(&rule("no_fix_reason = \"class 3 (x): y\"\n")).is_empty());
    }

    /// Fails by: the working file not linted, or a read that failed for any
    /// reason but absence answered as an absent config.
    #[test]
    fn run_lints_the_working_file_and_tells_absence_from_a_failed_read() {
        let dir = crate::scratch::scratch("lint-run");
        std::fs::write(
            dir.join(crate::config_model::CONFIG_FILE),
            "version = 1\nprotected = []\n",
        )
        .unwrap();
        let found = run(&dir, None, today()).unwrap();
        assert_eq!(
            found.iter().map(|smell| smell.id).collect::<Vec<_>>(),
            [EMPTY_PROTECTED_SET]
        );
        let absent = crate::scratch::scratch("lint-run-absent");
        let err = run(&absent, None, today()).unwrap_err();
        assert!(format!("{err:#}").contains("no config found"), "{err:#}");
        let unreadable = crate::scratch::scratch("lint-run-unreadable");
        std::fs::create_dir_all(unreadable.join(crate::config_model::CONFIG_FILE)).unwrap();
        let err = run(&unreadable, None, today()).unwrap_err();
        assert!(!format!("{err:#}").contains("no config found"), "{err:#}");
    }

    #[test]
    fn the_workspace_rust_version_is_read_beside_the_config() {
        let dir = crate::scratch::scratch("lint-rust-version");
        std::fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = []\n\n[workspace.package]\nrust-version = \"1.80\"\n",
        )
        .unwrap();
        let source = dir.join(crate::config_model::CONFIG_FILE);
        assert_eq!(
            workspace_rust_version(&source.to_string_lossy()).as_deref(),
            Some("1.80")
        );
        let elsewhere = crate::scratch::scratch("lint-rust-version-absent");
        let source = elsewhere.join(crate::config_model::CONFIG_FILE);
        assert_eq!(workspace_rust_version(&source.to_string_lossy()), None);
    }

    /// Fails by: the located RULES left unpruned, so a dropped row's columns
    /// are read as the next row's and its smell goes unreported.
    #[test]
    fn a_dropped_rule_row_does_not_lend_its_columns_to_the_next() {
        let text = "version = 1\n\n[[rule]]\nid = \"gone\"\nkind = \"forbid\"\n\
                    glob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"deny\"\n\
                    no_fix_reason = \"class 3 (x): y\"\nbogus = 1\n\n\
                    [[rule]]\nid = \"kept\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n\
                    pattern = \"x\"\nseverity = \"deny\"\n";
        let found = smells(text, "test", None, today(), &[]).unwrap();
        let lines: Vec<String> = found.iter().map(Smell::line_text).collect();
        assert!(
            lines.contains(&"batten.toml:13 remedy-undeclared".to_owned()),
            "the kept row owes its remedy at its own line: {lines:?}"
        );
    }

    /// A consumer tree holding one policy row over a two-module bundle: one
    /// module publishes the predicate id `filed-here`, the other is never entered.
    fn bundle_tree(name: &str) -> (std::path::PathBuf, String) {
        let dir = crate::scratch::scratch(name);
        std::fs::create_dir_all(dir.join("policy/set")).unwrap();
        std::fs::write(
            dir.join("policy/set/a.rego"),
            "package batten.waived\nimport rego.v1\n\nrules contains \"filed-here\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("policy/set/f.rego"),
            "package batten.f\nimport rego.v1\n\nf(x) := x\n",
        )
        .unwrap();
        let text = format!(
            "version = 1\n\n[[rule]]\nid = \"waived row\"\nkind = \"policy\"\n\
             scope = \"tree\"\nline_sources = [\"batten.toml\"]\nbundle = \"policy/set\"\n\
             severity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n{}",
            waiver_row("filed-here", "2099-01-01")
        );
        (dir, text)
    }

    /// CLOUD-2789: a POLICY rule whose module is absent from the tree leaves a
    /// gap in the set, so no bundle is returned for the set-level smells to
    /// answer over; with every module present, the set loads whole.
    ///
    /// Fails by: the gap read off the NON-policy rules, so a set missing one
    /// policy module is answered for as if it were whole.
    #[test]
    fn a_policy_module_absent_from_the_tree_returns_no_bundle() {
        let dir = crate::scratch::scratch("lint-loaded-from-tree-gap");
        std::fs::create_dir_all(dir.join("policy")).unwrap();
        for name in ["a", "b"] {
            std::fs::write(
                dir.join(format!("policy/{name}.rego")),
                format!("package batten.{name}\nimport rego.v1\n\nrules contains \"{name}-id\"\n"),
            )
            .unwrap();
        }
        let row = |name: &str| {
            format!(
                "[[rule]]\nid = \"{name} row\"\nkind = \"policy\"\nscope = \"tree\"\n\
                 line_sources = [\"batten.toml\"]\nmodule = \"policy/{name}.rego\"\n\
                 severity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n\n"
            )
        };
        let loaded = |names: &[&str]| {
            let text = names
                .iter()
                .fold(String::from("version = 1\n\n"), |text, name| {
                    text + &row(name)
                });
            loaded_from_tree(&dir, &config::parse(&text, "test").unwrap()).unwrap()
        };
        assert_eq!(loaded(&["a", "b"]).len(), 2, "every module present");
        assert!(loaded(&["a", "absent"]).is_empty(), "one module absent");
    }

    /// Fails by: a predicate id the bundle publishes refused as a typo; the
    /// abstention over an unloaded bundle dropped; or the set analysis located
    /// at a row that is not the bundle's own.
    #[test]
    fn a_bundles_published_id_is_waivable_and_its_dark_module_is_named_at_its_row() {
        let (dir, text) = bundle_tree("lint-bundle-waiver");
        let config = config::parse(&text, "test").unwrap();
        let bundles = crate::policy::load(
            &dir,
            &config.rules,
            crate::policy::Vocabulary::from(&config),
            crate::policy::ModuleChecks::Run,
            None,
        )
        .unwrap();
        assert!(bundles[0].declared().contains("filed-here"));
        let found = smells(&text, "test", None, today(), &bundles).unwrap();
        let lines: Vec<String> = found.iter().map(Smell::line_text).collect();
        assert_eq!(lines, ["batten.toml:4 policy-module-unswept"]);
        // Judged away from its tree, nothing loads: the id cannot be told from
        // a typo, so the waiver is not refused as one.
        assert!(
            smells(&text, "test", None, today(), &[])
                .unwrap()
                .is_empty()
        );
    }

    /// Fails by: a deferral whose condition the tree now shows held, unreported.
    #[test]
    fn a_deferral_reached_by_the_manifest_beside_the_config_is_named() {
        let dir = crate::scratch::scratch("lint-deferral-reached");
        std::fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = []\n\n[workspace.package]\nrust-version = \"1.80\"\n",
        )
        .unwrap();
        let text = "version = 1\n\n[[deferral]]\nissue = \"TEST-1\"\nfact = \"rust-version\"\n\
                    reaches = \"1.80\"\nreason = \"waits on the pin\"\n";
        let source = dir.join(crate::config_model::CONFIG_FILE);
        let found = smells(text, &source.to_string_lossy(), None, today(), &[]).unwrap();
        assert_eq!(
            found.iter().map(|smell| smell.id).collect::<Vec<_>>(),
            [DEFERRAL_REVERSED]
        );
    }

    #[test]
    fn a_smells_data_line_is_its_line_text() {
        let found = smell(EMPTY_PROTECTED_SET, "protected");
        assert_eq!(crate::output::Line::line(&found), found.line_text());
    }

    #[test]
    fn every_cause_is_a_refusal_and_an_admission_is_not() {
        // The gate's exit code is the count of these, so the predicate is
        // pinned here rather than only through the binary.
        for cause in Cause::ALL {
            assert!(Admission::Refused(*cause).is_refused(), "{cause:?}");
        }
        assert!(!Admission::Asked.is_refused());
    }

    #[test]
    fn each_admission_has_its_own_token() {
        for cause in Cause::ALL {
            assert_eq!(Admission::Refused(*cause).as_str(), "refused");
        }
        assert_eq!(Admission::Asked.as_str(), "asked");
    }
}

// `config lint` over the compiled binary: the host-rules payload a path names,
// and the located view a dropped row must not shift.
