//! Named regular expressions, declared in the one committed authority
//! (CLOUD-885).
//!
//! # Why a pattern may not be written inline in a module
//!
//! Enabling `regorus`'s `regex` builtin gave a policy module the matching
//! vocabulary [`crate::rules::RuleKind::Forbid`] has carried since CLOUD-283.
//! It also handed 86 queued bash migrations the closest-looking thing to the
//! `grep -E`/`sed -E`/`awk` they are being translated from, and a translator
//! reaches for whatever is cheapest to write.
//!
//! **The lever is cost, not prohibition.** A rule saying "do not regex things
//! that are not regular" cannot be a gate: "is this pattern parsing something
//! non-regular" is a judgement, and non-negotiable rule 3 says a gate resolves
//! to a command and an exit code over an object it decides. What *is* decidable
//! is where a pattern lives. So a regex costs a declaration — an id and a row in
//! `batten.toml` — while asking the same question of a parsed document or a
//! resolved invocation costs a field access. One-off patterns get priced; shared
//! ones stay cheap after the first.
//!
//! # Three things fall out, and none of them is friction for its own sake
//!
//! **Non-negotiable rule 1.** A tracker key — `TEAM-[0-9]+`, whatever the
//! consumer's team prefix happens to be — is a *consumer* identifier. Written
//! into a module under `crates/batten` it is a repo-agnosticism violation of
//! exactly the kind rule 1 names; written here it is where consumer facts
//! belong. `no-tracker-key-in-core` is the mechanism, and this paragraph is
//! written with a NEUTRAL prefix for the reason that row exists: spelling the
//! gated repository's own key here would make the doc explaining the rule the
//! first thing the rule fires on. [`crate::verbs::MutatingVerb`] already states this argument for the
//! mutating-verb table — "consumer-specific by nature, so it lives here and
//! never in the crate" — and this is the same table shape for the same reason.
//!
//! **Duplication becomes unwritable rather than detectable.** Measured on the
//! tree this engine gates, 2026-08-22 with comments stripped: 82 of 140 shell
//! programs use `grep -E`/`sed -E`/`awk`/`=~` over 338 sites, and one concept —
//! a tracker key — carries **19 distinct spellings across 17 programs**. The
//! bare `<prefix>-[0-9]+` form alone sits at 15 sites in 9 of them, with a glob
//! spelling beside the regexes and one program holding two variants of its own
//! pattern 52 lines apart. Those are correct regexes over a genuinely regular
//! thing, duplicated until they drifted. A named declaration has one home, so
//! the second author finds the first one's work instead of re-deriving it.
//!
//! **The inventory becomes reviewable data** (house style §11). Every pattern
//! the policy set can apply is readable out of one file, which is not true of
//! any tree where they are written inline.
//!
//! # What a module sees
//!
//! The set is projected into the evaluator's `data` document, so a reference
//! reads `data.batten.patterns["tracker-key"]`. It is deliberately NOT on
//! `input`: `input` is the subject under adjudication and changes per call,
//! while this is configuration, fixed for the life of the load.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::UsageError;

/// One declared regular expression.
///
/// Mirrors [`crate::verbs::MutatingVerb`]'s shape deliberately: a consumer-owned
/// table in the one committed authority, keyed by an id the config author picks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedPattern {
    /// The name a module references it by — the key under
    /// `data.batten.patterns`.
    ///
    /// Unique across the table. A repeated id would make
    /// `data.batten.patterns["x"]` ambiguous, and "which declaration answered
    /// me" is not a question a reviewer should have to resolve — the same
    /// reasoning [`crate::policy`] applies to two rows registering one module.
    pub id: String,
    /// The expression itself.
    ///
    /// VALIDATED WHERE IT IS READ and in full by [`validate_full`], which
    /// `batten config lint` runs over every edit of the authority (CLOUD-2904):
    /// load reads no expression, for the measured reason [`validate`] states.
    pub regex: String,
}

/// The declared table as compiled matchers, keyed by id.
///
/// **The one compiler**, and it is `pub(crate)` so that a boundary holding
/// resolved rows rather than a [`crate::hook::Policy`] can reach it
/// (CLOUD-1264). `Policy::compiled_patterns` delegates here. A second site
/// compiling this table would be free to drop a different pattern, and an
/// `{authority:…}` piece would then render a verdict on one path and `-` on the
/// other from the same rows.
///
/// A pattern that will not compile answers `None` rather than raising, which is
/// [`validate`]'s corollary: it has already refused a malformed expression at
/// load, so reaching this with one is impossible for a config that loaded, and
/// a panic here would make a boundary the reason work stops.
///
/// LAZY (CLOUD-2904): each row compiles on its first lookup, so a run pays for
/// the rows it reads and not for the whole table — see
/// [`batten_facts::pattern_table`].
#[must_use]
pub fn compiled(patterns: &[NamedPattern]) -> CompiledPatterns {
    CompiledPatterns::new(
        patterns
            .iter()
            .map(|pattern| (pattern.id.as_str(), pattern.regex.as_str())),
    )
}

pub use batten_facts::pattern_table::CompiledPatterns;

/// Refuse a malformed pattern table, at load: an id is non-empty and unique.
///
/// That rule is about the table rather than about any predicate that might use
/// it, and it costs nothing per row.
///
/// # No expression is read here
///
/// The registry is a table every config load walks, and a load happens on every
/// mediated call — the one path an agent waits on. So the cost of a row is paid
/// by every `batten hook`, whether or not any predicate on that call reads it,
/// and it is paid again for each row the campaign adds. Compiling was measured
/// first (ten `(?i)…[\s\S]*` rows, **110 ms** through `Regex::new`), then
/// parsing with `regex-syntax` (30.9M Ir of a cold case translated, 14.6M as
/// syntax alone, CLOUD-2904). Neither belongs on a path that reads no row.
///
/// **A row is validated where it is read**: a module's regorus match compiles
/// it from the `data` document, and [`CompiledPatterns`] on its first lookup.
/// **And every edit is validated in full** by [`validate_full`], which
/// `batten config lint` — the `config-loads` step, keyed on the authority's
/// content — runs before the edit lands.
///
/// # Errors
///
/// A [`UsageError`] (exit `1`) naming the offending id. The expression itself is
/// a **declaration** — a literal the config author wrote, the class `config
/// show` exists to echo — so naming it is inside non-negotiable rule 4, and
/// without it a refusal over a malformed pattern could not be acted on.
pub fn validate(patterns: &[NamedPattern]) -> anyhow::Result<()> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for pattern in patterns {
        if pattern.id.trim().is_empty() {
            return Err(UsageError::raise(String::from(
                "pattern: `id` cannot be blank — it is the name a module references, \
                 and an empty one names nothing",
            )));
        }
        if !seen.insert(pattern.id.as_str()) {
            return Err(UsageError::raise(format!(
                "pattern `{}` is declared twice; one concept, one spelling — \
                 `data.batten.patterns[\"{}\"]` cannot resolve to two expressions",
                pattern.id, pattern.id
            )));
        }
        // NO EXPRESSION IS READ AT LOAD (CLOUD-2904): a row is validated where
        // it is first read — a module's regorus match compiling it from the
        // `data` document, or `CompiledPatterns::get` — and in full by
        // [`validate_full`], which `batten config lint` runs over every edit of
        // the authority. Parsing every row at load cost a cold case 30.9M Ir
        // translated, and 14.6M as syntax alone (callgrind, 12 Dec), for rows
        // most calls never read.
    }
    Ok(())
}

/// [`validate`], then each expression TRANSLATED as `regex` would translate it
/// (CLOUD-2904): an unknown Unicode class, or a class able to match invalid
/// UTF-8, parses and is refused only here. Run by `batten config lint`, whose
/// step keys on the authority's content, so every edit is held to it before it
/// lands while the load path no longer pays for it.
///
/// # Errors
///
/// As [`validate`], naming the offending id.
pub fn validate_full(patterns: &[NamedPattern]) -> anyhow::Result<()> {
    validate(patterns)?;
    for pattern in patterns {
        regex_syntax::ParserBuilder::new()
            .utf8(true)
            .build()
            .parse(&pattern.regex)
            .map_err(|err| {
                UsageError::raise(format!(
                    "pattern `{}`: `{}` is not a valid expression: {err}",
                    pattern.id, pattern.regex
                ))
            })?;
    }
    Ok(())
}

/// The table as the evaluator's `data` document carries it.
///
/// `{"batten": {"patterns": {"<id>": "<regex>"}}}` — a flat map, because a
/// module's whole use of it is one lookup by name.
#[must_use]
pub fn data_document(patterns: &[NamedPattern]) -> batten_facts::json::Value {
    let mut map = batten_facts::json::Map::new();
    for pattern in patterns {
        map.insert(
            pattern.id.clone(),
            batten_facts::json::Value::from(pattern.regex.as_str()),
        );
    }
    batten_facts::json::json!({ "batten": { "patterns": batten_facts::json::Value::Object(map) } })
}

#[cfg(test)]
mod tests {
    use super::{NamedPattern, validate, validate_full};

    fn row(id: &str, regex: &str) -> NamedPattern {
        NamedPattern {
            id: String::from(id),
            regex: String::from(regex),
        }
    }

    fn full_refusal(patterns: &[NamedPattern], why: &str) -> String {
        match validate_full(patterns) {
            Ok(()) => panic!("{why}"),
            Err(err) => format!("{err}"),
        }
    }

    fn refusal(patterns: &[NamedPattern], why: &str) -> String {
        match validate(patterns) {
            Ok(()) => panic!("{why}"),
            Err(err) => format!("{err}"),
        }
    }

    /// The full check refuses a malformed expression and names its id.
    #[test]
    fn a_malformed_expression_is_refused_by_the_full_check_and_names_its_id() {
        let text = full_refusal(
            &[row("tracker-key", "(unclosed")],
            "an unbalanced group is not a regular expression",
        );
        assert!(text.contains("tracker-key"), "{text}");
        assert!(text.contains("is not a valid expression"), "{text}");
    }

    /// The premise of the assertion above: this table is otherwise accepted, so
    /// the refusal is about the expression rather than about the shape.
    #[test]
    fn a_well_formed_expression_loads() {
        if let Err(err) = validate(&[row("tracker-key", r"(?i)[A-Z]+-[0-9]+")]) {
            panic!("a well-formed expression is not a config fault: {err}");
        }
    }

    /// `utf8(true)` is set explicitly, so the class `Regex::new` refuses is
    /// still refused here. Without that call the parser accepts this and the
    /// fault surfaces at first use instead — which is the one behaviour the
    /// cheaper validation could have quietly dropped.
    ///
    /// THE EXPRESSION IS ASSEMBLED RATHER THAN WRITTEN, and that is the premise
    /// confirming itself a second time: `clippy::invalid_regex` reads a literal
    /// argument and refuses this one at `-D warnings`, so the only way to hand a
    /// known-bad pattern to a run-time API is to keep it out of the literal.
    #[test]
    fn a_pattern_able_to_match_invalid_utf8_is_still_refused() {
        let raw = format!("{}{}", r"(?-u)", r"\xFF");
        assert!(
            regex::Regex::new(&raw).is_err(),
            "the premise: the compiler refuses this, so the parser must too"
        );
        let text = match validate_full(&[row("raw-byte", &raw)]) {
            Ok(()) => panic!("a pattern able to match invalid UTF-8 is a config fault"),
            Err(err) => format!("{err}"),
        };
        assert!(text.contains("raw-byte"), "{text}");
    }

    /// LOAD CHECKS SYNTAX, LINT TRANSLATES (CLOUD-2904): an unknown Unicode
    /// class is well-formed syntax, so it loads; `validate_full` — what `batten
    /// config lint` runs — refuses it, and so does the first compile.
    ///
    /// Fails by: the load path translating again, or `validate_full` checking
    /// syntax alone.
    #[test]
    fn an_unknown_unicode_class_loads_and_is_refused_by_the_full_check() {
        let raw = format!("{}{}", r"\p{", "NoSuchClass}");
        let rows = [row("unknown-class", &raw)];
        if let Err(err) = validate(&rows) {
            panic!("syntax alone is checked at load: {err}");
        }
        let text = match validate_full(&rows) {
            Ok(()) => panic!("an unknown class is refused by the full check"),
            Err(err) => format!("{err}"),
        };
        assert!(text.contains("unknown-class"), "{text}");
        assert!(
            regex::Regex::new(&raw).is_err(),
            "and the first compile refuses it"
        );
    }

    /// A SYNTAX ERROR LOADS, AND IS REFUSED WHERE THE ROW IS READ (CLOUD-2904):
    /// load reads no expression, so the full check and the first compile are
    /// what refuse it.
    ///
    /// Fails by: load parsing expressions again, or `validate_full` skipping
    /// a row's syntax.
    #[test]
    fn a_syntax_error_loads_and_is_refused_where_it_is_read() {
        let raw = format!("{}{}", "a{2", ",1}");
        let rows = [row("broken", &raw)];
        if let Err(err) = validate(&rows) {
            panic!("load reads no expression: {err}");
        }
        let text = match validate_full(&rows) {
            Ok(()) => panic!("a reversed repetition range is refused by the full check"),
            Err(err) => format!("{err}"),
        };
        assert!(text.contains("broken"), "{text}");
        assert!(regex::Regex::new(&raw).is_err(), "and at first compile");
    }

    /// One concept, one spelling — the rule that is about the table rather than
    /// about any one expression.
    #[test]
    fn an_id_declared_twice_is_refused() {
        let text = refusal(
            &[row("key", "a"), row("key", "b")],
            "two expressions cannot answer to one name",
        );
        assert!(text.contains("declared twice"), "{text}");
    }

    /// Fails by: the compiled table emptied, so every `{authority:…}` piece
    /// renders `-` over rows that loaded.
    #[test]
    fn every_well_formed_row_compiles_under_its_id() {
        let compiled = super::compiled(&[row("key", "[A-Z]+"), row("bad", "(unclosed")]);
        assert!(
            compiled.get("bad").is_none(),
            "a malformed row answers nothing"
        );
        let Some(key) = compiled.get("key") else {
            panic!("compiles under its id");
        };
        assert!(key.is_match("ABC"));
    }

    /// Fails by: the evaluator's document emptied, so a module's lookup by
    /// name finds nothing.
    #[test]
    fn the_data_document_maps_each_id_to_its_expression() {
        assert_eq!(
            super::data_document(&[row("key", "[A-Z]+")]),
            batten_facts::json::json!({"batten": {"patterns": {"key": "[A-Z]+"}}})
        );
    }
}
