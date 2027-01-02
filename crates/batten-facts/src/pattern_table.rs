//! The `[[pattern]]` table as a run reads it: each expression compiled on the
//! first lookup of its id, never before (CLOUD-2904).
//!
//! # Why lazily
//!
//! A run used to build a `regex::Regex` for EVERY declared row before it decided
//! anything, whether or not any rule, register or traversal on that run read the
//! row. Measured on a one-row `policy` run over a five-file tree: 65% of a warm
//! run, about 30 ms, was `regex_automata::meta::Builder::build` over rows nothing
//! looked up. A policy module reads its patterns through the `data` document and
//! never through this table, so on that run every build was waste — and the same
//! table is built on the mediated path, where the budget is per call.
//!
//! Every consumer asks for one id at a time ([`Self::get`]), so the cost now
//! follows the rows a run actually uses. A row is compiled at most once per
//! table: the cell holds the answer, a refusal included.
//!
//! # Why a malformed row answers `None` rather than refusing
//!
//! A malformed row is refused before it lands, by `pattern::validate_full` in
//! `batten config lint` — the step every edit of the authority passes — and no
//! longer at every load (CLOUD-2904). A refusal here would make a boundary the
//! reason work stops, so a row that will not compile reads as absent.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The declared rows by id, each compiled on its first [`Self::get`].
#[derive(Debug, Default)]
pub struct CompiledPatterns {
    rows: BTreeMap<String, Row>,
}

#[derive(Debug)]
struct Row {
    expression: String,
    compiled: OnceLock<Option<regex::Regex>>,
}

impl CompiledPatterns {
    /// The table declaring no row, usable in a `static`.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            rows: BTreeMap::new(),
        }
    }

    /// A table over `(id, expression)` pairs. Nothing is compiled here.
    ///
    /// A repeated id keeps its LAST expression, as collecting the eager table
    /// into a map did.
    pub fn new<I, K, V>(rows: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            rows: rows
                .into_iter()
                .map(|(id, expression)| {
                    (
                        id.into(),
                        Row {
                            expression: expression.into(),
                            compiled: OnceLock::new(),
                        },
                    )
                })
                .collect(),
        }
    }

    /// The compiled expression `id` names, built now if this is its first
    /// lookup. `None` for an id the table does not declare, or for a row
    /// whose expression does not compile.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&regex::Regex> {
        let row = self.rows.get(id)?;
        row.compiled
            .get_or_init(|| regex::Regex::new(&row.expression).ok())
            .as_ref()
    }

    /// The expression `id` declares, without compiling it, with its compiled
    /// form when an earlier [`Self::get`] already built one. `None` for an id
    /// the table does not declare.
    #[must_use]
    pub fn declared(&self, id: &str) -> Option<(&str, Option<&regex::Regex>)> {
        let row = self.rows.get(id)?;
        Some((&row.expression, row.compiled.get().and_then(Option::as_ref)))
    }

    /// How many rows have been compiled so far: the observable this module's
    /// whole reason for existing is about.
    #[must_use]
    pub fn compiled_count(&self) -> usize {
        self.rows
            .values()
            .filter(|row| row.compiled.get().is_some())
            .count()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::CompiledPatterns;

    /// Fails by: building every row up front (the eager table), so a run that
    /// looks up one id pays for all of them.
    #[test]
    fn only_the_rows_looked_up_are_compiled() {
        let table = CompiledPatterns::new([("a", "^a$"), ("b", "^b$"), ("c", "^c$")]);
        assert_eq!(table.compiled_count(), 0, "construction compiles nothing");
        assert!(table.get("b").expect("declared").is_match("b"));
        assert_eq!(table.compiled_count(), 1, "one lookup, one build");
        let first: *const regex::Regex = table.get("b").expect("declared");
        let again: *const regex::Regex = table.get("b").expect("declared");
        assert_eq!(first, again, "a row is built once, then reused");
        assert_eq!(table.compiled_count(), 1);
    }

    /// Fails by: an undeclared id answering, or a malformed row panicking
    /// rather than answering `None` as the eager table's `filter_map` did.
    #[test]
    fn an_undeclared_or_malformed_row_answers_none() {
        let table = CompiledPatterns::new([("bad", "("), ("ok", "x")]);
        assert!(table.get("missing").is_none());
        assert!(table.get("bad").is_none());
        assert!(table.get("ok").is_some());
    }

    /// Fails by: a repeated id keeping its first expression instead of its last.
    #[test]
    fn a_repeated_id_keeps_its_last_expression() {
        let table = CompiledPatterns::new([("id", "^first$"), ("id", "^last$")]);
        assert!(table.get("id").expect("declared").is_match("last"));
    }
}
