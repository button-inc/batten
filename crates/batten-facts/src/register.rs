//! The `[[register]]` table: a declared key set a `reference` rule resolves
//! cited tokens against (CLOUD-2005).
//!
//! # Why the set is DECLARED rather than written in a module
//!
//! *Every cited token resolves to a key of a declared set* is one predicate, and
//! a consumer was hand-writing it in five places — the GFM cell grammar in RE2,
//! a second copy in a script, a test keeping the two agreeing, and a join that
//! re-scanned every register row per row. Measured on the consumer that filed
//! it: 94.6 s for one policy row whose twelve register ids were that join. The
//! grammar and the join belong to the engine; the vocabulary (which files, which
//! column, which frontmatter node) is the consumer's, so it lives in
//! `batten.toml` exactly as `[[pattern]]` and `[[traversal]]` rows do
//! (non-negotiable rule 1).
//!
//! # Layering
//!
//! Pure. This module opens no files: the caller acquires each declared path once
//! and hands over its lines or its parsed frontmatter, so the register cannot
//! become a second acquirer — [`crate::graph`]'s posture, one surface over.
//!
//! # Could-not-look is not an empty set
//!
//! A declared path matching nothing, or a document that will not parse, makes
//! the WHOLE register [`Built::CouldNotLook`]. A reference rule reading an empty
//! set would refuse every citation in the tree for a reason that is about the
//! config, and one reading it as "nothing to check" would pass a tree it never
//! looked at — CLOUD-1793's class, from both sides.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::UsageError;
use crate::facts::Node;

/// Where a register's keys come from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "source", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Source {
    /// GFM table rows: the key is one column of every data row.
    Table {
        /// The 1-based column holding the key.
        key: usize,
        /// How many cells every data row carries. DECLARED, never read from the
        /// header: a header is content, and a register whose width is whatever
        /// its first line says cannot refuse its first line.
        width: usize,
        /// Only rows whose key cell starts with this prefix are rows of the
        /// register. A file mixing a register table with prose tables declares
        /// it; absent, every data row of every table in the file counts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row_prefix: Option<String>,
        /// A `[[pattern]]` id every key must match in full.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_pattern: Option<String>,
        /// Per-column `[[pattern]]` ids, keyed by 1-based column. Each
        /// NON-EMPTY cell must match its column's pattern in full; an empty cell
        /// is not a claim and is never checked.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        patterns: BTreeMap<String, String>,
        /// Whether a key may appear on two rows, across every declared path.
        #[serde(default)]
        unique: bool,
    },
    /// Documents whose frontmatter `key_node` names the key (a scalar or a list).
    Documents {
        /// The dotted node holding the key.
        key_node: String,
        /// A document carrying one of these values at the named node is not a
        /// witness — it contributes no key.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        refused_values: BTreeMap<String, Vec<String>>,
    },
    /// Tracked paths: the key is a `[[pattern]]`'s one capture group over the path.
    Tree {
        /// The `[[pattern]]` id; it must carry exactly one capture group.
        pattern: String,
    },
}

/// One declared key set, keyed by an id a `reference` rule names.
///
/// NO `deny_unknown_fields` HERE, and that is not a relaxation: serde does not
/// support it beside `#[serde(flatten)]`, and with both every `[[register]]` row
/// failed to parse and was pruned as unresolved. Every key that is not `id` or
/// `paths` reaches the flattened [`Source`], which does deny unknown fields, so
/// a misspelt key is still refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct DeclaredRegister {
    /// The name a `reference` rule resolves against.
    pub id: String,
    /// Globs over tracked paths, unioned.
    pub paths: Vec<String>,
    /// Where the keys come from.
    #[serde(flatten)]
    pub source: Source,
}

/// What a `kind = "reference"` row cites and resolves against (CLOUD-2005).
///
/// One nested table rather than seven more columns on [`crate::rules::Rule`],
/// which already carries one per kind: every field here means something only to
/// this kind, so they travel together and are refused together on any other.
///
/// The CITER is one of three shapes, chosen by which fields are set:
/// `from_register` + `column` (another register's cells, optionally `split`);
/// else the row's `glob` + `regex` (each capture-group-1 hit, else each whole
/// hit, on each line); else the row's `glob` + `format` + `node` (a frontmatter
/// scalar or list).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cites {
    /// The register every cited token must be a key of.
    pub register: String,
    /// Cite the cells of this register's `column` rather than lines or a node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_register: Option<String>,
    /// The 1-based column `from_register` cites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    /// Split a cited cell on this separator; each trimmed member is a token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<String>,
    /// Only tokens that are keys of this register are this rule's business.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<String>,
    /// A `[[pattern]]` id whose first capture group over a path names its
    /// partition; the join is scoped to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<String>,
    /// `"citer"` joins each token to the citer's directory before resolving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_to: Option<RelativeTo>,
    /// Also refuse every key no citation names (set equality).
    #[serde(default)]
    pub inverse: bool,
}

/// What a cited token is joined to before it is resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RelativeTo {
    /// The directory of the file the token was cited in.
    Citer,
}

/// `token` joined to the directory of `citer`, `.`/`..` folded lexically.
#[must_use]
pub fn joined(citer: &str, token: &str) -> String {
    let mut parts: Vec<&str> = match citer.rsplit_once('/') {
        Some((dir, _)) => dir.split('/').collect(),
        None => Vec::new(),
    };
    for segment in token.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Where a key was witnessed: a path and, for a table row, its line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Witness {
    /// The tracked path.
    pub path: String,
    /// The 1-based line, where the witness is a row.
    pub line: Option<usize>,
}

/// A defect in the register itself, found while building it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Defect {
    /// A key on a second row of a `unique` register.
    Duplicated(Witness),
    /// A data row whose cell count is not the declared width.
    Width(Witness),
    /// A key cell that does not match `key_pattern`.
    Malformed(Witness),
}

/// A register, built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Built {
    /// Every key and where it was seen, plus any defect in the register itself.
    Keys {
        /// Key to its witnesses, in path-then-line order.
        keys: BTreeMap<String, Vec<Witness>>,
        /// Defects found while building.
        defects: Vec<Defect>,
    },
    /// A declared path matched nothing, or a witness could not be read.
    CouldNotLook {
        /// The path that could not be read, or the glob that matched nothing.
        at: String,
    },
}

impl Built {
    /// Whether `key` is in the set. `None` is could-not-look.
    #[must_use]
    pub fn contains(&self, key: &str) -> Option<bool> {
        match self {
            Built::Keys { keys, .. } => Some(keys.contains_key(key)),
            Built::CouldNotLook { .. } => None,
        }
    }
}

/// The cells of one GFM table row, or `None` where the line is not a data row.
///
/// THE ONE ROW GRAMMAR. A cell runs to the next UNESCAPED `|`; `\|` stays in its
/// cell and is unescaped to `|`. Splitting on every `|` was the consumer's bug:
/// a name containing `\|` shifted every later column, and "the row stopped being
/// SEEN rather than starting to fail". Header and separator rows are not data:
/// the separator is recognised by shape, and the header is the row immediately
/// above it.
#[must_use]
pub fn cells(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    let body = trimmed.strip_prefix('|')?;
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.peek() == Some(&'|') => {
                cell.push('|');
                chars.next();
            }
            '|' => {
                out.push(cell.trim().to_owned());
                cell.clear();
            }
            other => cell.push(other),
        }
    }
    // A row without a trailing pipe still ends its last cell at end of line.
    // No `closed` flag: a pipe clears the cell, so a row that ended on one
    // leaves it empty, and the emptiness test alone decides (cargo-mutants
    // found the flag's `&&` was an equivalent mutant).
    if !cell.trim().is_empty() {
        out.push(cell.trim().to_owned());
    }
    Some(out)
}

/// Whether `cells` is a GFM separator row (`---`, `:--`, `--:`, `:-:`).
fn is_separator(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let inner = cell.trim_start_matches(':').trim_end_matches(':');
            !inner.is_empty() && inner.chars().all(|ch| ch == '-')
        })
}

/// Every data row of every table in `lines`, as `(1-based line, cells)`.
///
/// A line is a header when the next line is a separator; the separator itself is
/// skipped. Everything else that starts with `|` is a data row.
#[must_use]
pub fn data_rows(lines: &[String]) -> Vec<(usize, Vec<String>)> {
    let parsed: Vec<Option<Vec<String>>> = lines.iter().map(|line| cells(line)).collect();
    let mut rows = Vec::new();
    for (index, row) in parsed.iter().enumerate() {
        let Some(row) = row else { continue };
        if is_separator(row) {
            continue;
        }
        let next_is_separator = parsed
            .get(index + 1)
            .and_then(Option::as_ref)
            .is_some_and(|next| is_separator(next));
        if next_is_separator {
            continue;
        }
        rows.push((index + 1, row.clone()));
    }
    rows
}

/// One acquired witness file, handed in by the caller.
#[derive(Debug)]
pub enum Input<'a> {
    /// A file's lines, for a table register.
    Lines {
        /// The tracked path.
        path: &'a str,
        /// Its lines, endings removed.
        lines: &'a [String],
    },
    /// A document's frontmatter, for a document register.
    Document {
        /// The tracked path.
        path: &'a str,
        /// The parsed frontmatter, or `None` where it could not be parsed.
        node: Option<&'a Node>,
    },
    /// A tracked path, for a tree register.
    Path(&'a str),
}

/// Build `register` from its acquired inputs.
///
/// `patterns` is the compiled `[[pattern]]` table ([`crate::pattern`]); every
/// id the row names is resolved there, so this stays pure. An id it does not
/// carry was refused at load. `inputs` empty is could-not-look (`at` is the
/// first declared glob).
#[must_use]
pub fn build(
    register: &DeclaredRegister,
    patterns: &crate::pattern_table::CompiledPatterns,
    inputs: &[Input<'_>],
) -> Built {
    let key_pattern = match &register.source {
        Source::Table { key_pattern, .. } => key_pattern.as_ref().and_then(|id| patterns.get(id)),
        Source::Tree { pattern } => patterns.get(pattern),
        Source::Documents { .. } => None,
    };
    if inputs.is_empty() {
        return Built::CouldNotLook {
            at: register.paths.first().cloned().unwrap_or_default(),
        };
    }
    let mut keys: BTreeMap<String, Vec<Witness>> = BTreeMap::new();
    let mut defects = Vec::new();
    for input in inputs {
        match (input, &register.source) {
            (Input::Lines { path, lines }, Source::Table { .. }) => {
                table_rows(
                    &register.source,
                    patterns,
                    key_pattern,
                    path,
                    lines,
                    &mut keys,
                    &mut defects,
                );
            }
            (
                Input::Document { path, node },
                Source::Documents {
                    key_node,
                    refused_values,
                },
            ) => {
                let Some(node) = node else {
                    return Built::CouldNotLook {
                        at: (*path).to_owned(),
                    };
                };
                if refused(node, refused_values) {
                    continue;
                }
                for value in scalars(node, key_node) {
                    keys.entry(value).or_default().push(Witness {
                        path: (*path).to_owned(),
                        line: None,
                    });
                }
            }
            (Input::Path(path), Source::Tree { .. }) => {
                if let Some(captured) = key_pattern
                    .and_then(|re| re.captures(path))
                    .and_then(|caps| caps.get(1))
                {
                    keys.entry(captured.as_str().to_owned())
                        .or_default()
                        .push(Witness {
                            path: (*path).to_owned(),
                            line: None,
                        });
                }
            }
            // A mismatched input is the caller's bug, not the tree's; it
            // contributes nothing rather than inventing a key.
            _ => {}
        }
    }
    for witnesses in keys.values_mut() {
        witnesses.sort();
    }
    defects.sort();
    Built::Keys { keys, defects }
}

/// Read one table file's data rows into `keys`, recording width, malformed and
/// duplicate defects. [`build`]'s table arm, separate for clippy's line budget.
fn table_rows(
    source: &Source,
    patterns: &crate::pattern_table::CompiledPatterns,
    key_pattern: Option<&regex::Regex>,
    path: &str,
    lines: &[String],
    keys: &mut BTreeMap<String, Vec<Witness>>,
    defects: &mut Vec<Defect>,
) {
    let Source::Table {
        key,
        width,
        unique,
        patterns: columns,
        ..
    } = source
    else {
        return;
    };
    for (line, row) in keyed_rows(source, lines) {
        let Some(cell) = row.get(key.saturating_sub(1)) else {
            continue;
        };
        let witness = Witness {
            path: path.to_owned(),
            line: Some(line),
        };
        // A defective row is reported and never keyed: a shifted cell is text
        // the register never declared, and a citation of it must not resolve.
        let wide = row.len() != *width;
        if wide {
            defects.push(Defect::Width(witness.clone()));
        }
        let column_malformed = columns.iter().any(|(column, id)| {
            let at = column.parse::<usize>().unwrap_or(0).saturating_sub(1);
            row.get(at).is_some_and(|value| {
                !value.is_empty() && patterns.get(id).is_some_and(|re| !full_match(re, value))
            })
        });
        let key_malformed = key_pattern.is_some_and(|re| !full_match(re, cell));
        if column_malformed || key_malformed {
            defects.push(Defect::Malformed(witness.clone()));
        }
        if wide || key_malformed {
            continue;
        }
        let seen = keys.entry(cell.clone()).or_default();
        if *unique && !seen.is_empty() {
            defects.push(Defect::Duplicated(witness.clone()));
        }
        seen.push(witness);
    }
}

/// The data rows a table register keys, as `(line, cells)`: [`data_rows`]
/// narrowed by the register's `row_prefix` on its key cell.
///
/// **One filter for both readers.** A rule citing a register's column reads
/// the same rows the register keys, so a header or prose row the register
/// skips is never a citation either. Every other source yields nothing.
#[must_use]
pub fn keyed_rows(source: &Source, lines: &[String]) -> Vec<(usize, Vec<String>)> {
    let Source::Table {
        key, row_prefix, ..
    } = source
    else {
        return Vec::new();
    };
    data_rows(lines)
        .into_iter()
        .filter(|(_, row)| {
            row_prefix.as_deref().is_none_or(|prefix| {
                row.get(key.saturating_sub(1))
                    .is_some_and(|cell| cell.starts_with(prefix))
            })
        })
        .collect()
}

/// Whether `re` matches the whole of `text`.
fn full_match(re: &regex::Regex, text: &str) -> bool {
    re.find(text)
        .is_some_and(|found| found.start() == 0 && found.end() == text.len())
}

/// Whether `node` carries a refused value at any declared node.
fn refused(node: &Node, refused_values: &BTreeMap<String, Vec<String>>) -> bool {
    refused_values.iter().any(|(path, values)| {
        scalars(node, path)
            .iter()
            .any(|value| values.iter().any(|refused| refused == value))
    })
}

/// The scalar values at a dotted node: one for a scalar, each item for a list.
///
/// POLYMORPHIC ON PURPOSE: a field written as a string in one document and a
/// list in the next is the same field, measured 45/15 in the consumer that
/// filed CLOUD-1868. A `name[].sub` segment reads `sub` from each list item.
#[must_use]
pub fn scalars(node: &Node, path: &str) -> Vec<String> {
    let (head, tail) = match path.split_once("[].") {
        Some((head, tail)) => (head, Some(tail)),
        None => (path, None),
    };
    let crate::facts::Look::Is(at) = node.at(head) else {
        return Vec::new();
    };
    match (at, tail) {
        (Node::List(items), Some(tail)) => {
            items.iter().flat_map(|item| scalars(item, tail)).collect()
        }
        (Node::List(items), None) => items.iter().filter_map(Node::scalar).collect(),
        (other, None) => other.scalar().into_iter().collect(),
        (_, Some(_)) => Vec::new(),
    }
}

/// One cited token, where it was cited, and the partition it was cited in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Citation {
    /// The token, as cited.
    pub token: String,
    /// Where: the citer's path and, for a line or a row, its line.
    pub at: Witness,
}

/// Why a reference rule refused.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    /// A cited token is not a key of the register (in its partition).
    Unresolved(Citation),
    /// A key no citer names — `inverse` only. Reported at the key's witness.
    Uncited(Witness),
    /// A defect in the register itself.
    Register(Defect),
    /// The register could not be looked at; nothing about the citations is known.
    CouldNotLook(String),
}

/// Which partition `path` falls in: `partition`'s first capture group, or the
/// root partition (`""`) when it does not match.
///
/// THE JOIN IS SCOPED, NOT GLOBAL. A witness under one workspace admitting a
/// citer under another is a cross-tree claim nobody made.
#[must_use]
pub fn partition_of(partition: Option<&regex::Regex>, path: &str) -> String {
    partition
        .and_then(|re| re.captures(path))
        .and_then(|caps| caps.get(1))
        .map_or_else(String::new, |found| found.as_str().to_owned())
}

/// Resolve `citations` against `register`.
///
/// `within` narrows the citations to tokens that are keys of a second built set
/// (a token outside it is not this rule's business). `partition` scopes each
/// lookup to witnesses in the citer's own partition. `inverse` also refuses
/// every key no citation names, which makes the rule set equality.
///
/// Linear in citations plus keys: every lookup is a map probe, never a rescan.
#[must_use]
pub fn resolve(
    register: &Built,
    citations: &[Citation],
    within: Option<&Built>,
    partition: Option<&regex::Regex>,
    inverse: bool,
) -> Vec<Refusal> {
    let Built::Keys { keys, defects } = register else {
        let Built::CouldNotLook { at } = register else {
            return Vec::new();
        };
        return vec![Refusal::CouldNotLook(at.clone())];
    };
    if let Some(Built::CouldNotLook { at }) = within {
        return vec![Refusal::CouldNotLook(at.clone())];
    }
    let mut out: Vec<Refusal> = defects.iter().cloned().map(Refusal::Register).collect();
    let mut cited: BTreeSet<(&str, String)> = BTreeSet::new();
    for citation in citations {
        if within.is_some_and(|set| set.contains(&citation.token) == Some(false)) {
            continue;
        }
        let here = partition_of(partition, &citation.at.path);
        let admitted = keys.get(&citation.token).is_some_and(|witnesses| {
            partition.is_none()
                || witnesses
                    .iter()
                    .any(|witness| partition_of(partition, &witness.path) == here)
        });
        if admitted {
            cited.insert((citation.token.as_str(), here));
        } else {
            out.push(Refusal::Unresolved(citation.clone()));
        }
    }
    if inverse {
        for (key, witnesses) in keys {
            for witness in witnesses {
                let there = partition_of(partition, &witness.path);
                if !cited.contains(&(key.as_str(), there)) {
                    out.push(Refusal::Uncited(witness.clone()));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Refuse a malformed table at load (house style §8).
///
/// # Errors
///
/// A [`UsageError`] for a blank or repeated id, no `paths`, a zero `key` or
/// `width`, a `key` past `width`, or a blank `key_node`.
pub fn validate(registers: &[DeclaredRegister]) -> anyhow::Result<()> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for row in registers {
        if row.id.trim().is_empty() {
            return Err(UsageError::raise(String::from(
                "register: `id` cannot be blank — it is the name a reference rule \
                 resolves against, and an empty one names nothing",
            )));
        }
        if !seen.insert(row.id.as_str()) {
            return Err(UsageError::raise(format!(
                "register `{}` is declared twice; a reference cannot resolve \
                 against two sets under one name",
                row.id
            )));
        }
        if row.paths.is_empty() || row.paths.iter().any(|glob| glob.trim().is_empty()) {
            return Err(UsageError::raise(format!(
                "register `{}`: `paths` must name at least one non-blank glob",
                row.id
            )));
        }
        match &row.source {
            Source::Table { key, width, .. } => {
                if *key == 0 || *width == 0 || key > width {
                    return Err(UsageError::raise(format!(
                        "register `{}`: `key` and `width` are 1-based and `key` \
                         must be a column within `width`",
                        row.id
                    )));
                }
            }
            Source::Documents { key_node, .. } => {
                if key_node.trim().is_empty() {
                    return Err(UsageError::raise(format!(
                        "register `{}`: `key_node` cannot be blank",
                        row.id
                    )));
                }
            }
            Source::Tree { pattern } => {
                if pattern.trim().is_empty() {
                    return Err(UsageError::raise(format!(
                        "register `{}`: `pattern` cannot be blank",
                        row.id
                    )));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(ToOwned::to_owned).collect()
    }

    fn table(width: usize, unique: bool) -> DeclaredRegister {
        DeclaredRegister {
            id: String::from("keyset"),
            paths: vec![String::from("a.md"), String::from("b.md")],
            source: Source::Table {
                key: 1,
                width,
                row_prefix: None,
                key_pattern: None,
                patterns: BTreeMap::new(),
                unique,
            },
        }
    }

    #[test]
    fn an_escaped_pipe_stays_in_its_cell() {
        assert_eq!(
            cells(r"| a\|b | c |"),
            Some(vec![String::from("a|b"), String::from("c")])
        );
    }

    #[test]
    fn an_unescaped_pipe_widens_the_row() {
        assert_eq!(cells("| a|b | c |").map(|row| row.len()), Some(3));
    }

    #[test]
    fn keyed_rows_skip_a_row_whose_key_lacks_the_prefix() {
        let source = Source::Table {
            key: 1,
            width: 2,
            row_prefix: Some(String::from("cap-")),
            key_pattern: None,
            patterns: BTreeMap::new(),
            unique: false,
        };
        let text = lines("| id | file |\n| --- | --- |\n| cap-a | a.md |\n| note | x |");
        let rows = keyed_rows(&source, &text);
        assert_eq!(
            rows,
            vec![(3, vec![String::from("cap-a"), String::from("a.md")])]
        );
    }

    #[test]
    fn header_and_separator_are_not_data() {
        let rows = data_rows(&lines("| id | x |\n| --- | :-: |\n| k1 | 1 |"));
        assert_eq!(rows, vec![(3, vec![String::from("k1"), String::from("1")])]);
    }

    #[test]
    fn a_wide_row_is_a_width_defect_and_the_escaped_one_is_quiet() {
        let reg = table(2, false);
        let text = lines("| k | v |\n| - | - |\n| a|b | 1 |\n| a\\|b | 1 |");
        let Built::Keys { defects, keys } = build(
            &reg,
            &crate::pattern_table::CompiledPatterns::default(),
            &[Input::Lines {
                path: "a.md",
                lines: &text,
            }],
        ) else {
            panic!("built");
        };
        assert_eq!(
            defects,
            vec![Defect::Width(Witness {
                path: String::from("a.md"),
                line: Some(3)
            })]
        );
        assert!(keys.contains_key("a|b"));
        assert!(
            !keys.contains_key("a"),
            "a wide row's shifted cell is not a key"
        );
    }

    #[test]
    fn a_key_in_two_paths_is_duplicated_across_the_union() {
        let reg = table(2, true);
        let a = lines("| k1 | 1 |");
        let b = lines("| k1 | 2 |");
        let built = build(
            &reg,
            &crate::pattern_table::CompiledPatterns::default(),
            &[
                Input::Lines {
                    path: "a.md",
                    lines: &a,
                },
                Input::Lines {
                    path: "b.md",
                    lines: &b,
                },
            ],
        );
        let Built::Keys { defects, .. } = built else {
            panic!("built");
        };
        assert_eq!(
            defects,
            vec![Defect::Duplicated(Witness {
                path: String::from("b.md"),
                line: Some(1)
            })]
        );
    }

    #[test]
    fn no_inputs_is_could_not_look_never_empty() {
        assert!(matches!(
            build(
                &table(2, false),
                &crate::pattern_table::CompiledPatterns::default(),
                &[]
            ),
            Built::CouldNotLook { .. }
        ));
    }

    fn doc(pairs: &[(&str, Node)]) -> Node {
        Node::Map(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn a_refused_witness_contributes_no_key() {
        let reg = DeclaredRegister {
            id: String::from("attested"),
            paths: vec![String::from("att/*.md")],
            source: Source::Documents {
                key_node: String::from("names"),
                refused_values: BTreeMap::from([(
                    String::from("stability"),
                    vec![String::from("unstable")],
                )]),
            },
        };
        let good = doc(&[
            ("names", Node::Text(String::from("key-a"))),
            ("stability", Node::Text(String::from("stable"))),
        ]);
        let bad = doc(&[
            ("names", Node::Text(String::from("key-b"))),
            ("stability", Node::Text(String::from("unstable"))),
        ]);
        let built = build(
            &reg,
            &crate::pattern_table::CompiledPatterns::default(),
            &[
                Input::Document {
                    path: "att/1.md",
                    node: Some(&good),
                },
                Input::Document {
                    path: "att/2.md",
                    node: Some(&bad),
                },
            ],
        );
        assert_eq!(built.contains("key-a"), Some(true));
        assert_eq!(built.contains("key-b"), Some(false));
    }

    #[test]
    fn an_unparseable_witness_is_could_not_look() {
        let reg = DeclaredRegister {
            id: String::from("d"),
            paths: vec![String::from("*.md")],
            source: Source::Documents {
                key_node: String::from("k"),
                refused_values: BTreeMap::new(),
            },
        };
        assert_eq!(
            build(
                &reg,
                &crate::pattern_table::CompiledPatterns::default(),
                &[Input::Document {
                    path: "x.md",
                    node: None
                }]
            )
            .contains("k"),
            None
        );
    }

    #[test]
    fn scalars_read_a_string_a_list_and_a_list_of_maps() {
        let node = doc(&[
            ("one", Node::Text(String::from("a"))),
            (
                "many",
                Node::List(vec![
                    Node::Text(String::from("b")),
                    Node::Text(String::from("c")),
                ]),
            ),
            (
                "consumes",
                Node::List(vec![doc(&[("id", Node::Text(String::from("d")))])]),
            ),
        ]);
        assert_eq!(scalars(&node, "one"), vec!["a"]);
        assert_eq!(scalars(&node, "many"), vec!["b", "c"]);
        assert_eq!(scalars(&node, "consumes[].id"), vec!["d"]);
    }

    // ---- Cases added for cargo-mutants' survivors over this file. ----

    #[test]
    fn a_backslash_not_before_a_pipe_stays_in_its_cell() {
        assert_eq!(
            cells(r"| a\b | c |"),
            Some(vec![String::from(r"a\b"), String::from("c")])
        );
    }

    #[test]
    fn a_row_without_a_trailing_pipe_keeps_its_last_cell() {
        assert_eq!(
            cells("| a | b"),
            Some(vec![String::from("a"), String::from("b")])
        );
    }

    fn compiled(pairs: &[(&str, &str)]) -> crate::pattern_table::CompiledPatterns {
        for (_, re) in pairs {
            regex::Regex::new(re).expect("test regex");
        }
        crate::pattern_table::CompiledPatterns::new(pairs.iter().copied())
    }

    fn table_with(
        row_prefix: Option<&str>,
        key_pattern: Option<&str>,
        patterns: &[(&str, &str)],
    ) -> DeclaredRegister {
        DeclaredRegister {
            id: String::from("keyset"),
            paths: vec![String::from("a.md")],
            source: Source::Table {
                key: 1,
                width: 2,
                row_prefix: row_prefix.map(ToOwned::to_owned),
                key_pattern: key_pattern.map(ToOwned::to_owned),
                patterns: patterns
                    .iter()
                    .map(|(column, id)| ((*column).to_owned(), (*id).to_owned()))
                    .collect(),
                unique: false,
            },
        }
    }

    fn defects_of(built: Built) -> Vec<Defect> {
        match built {
            Built::Keys { defects, .. } => defects,
            Built::CouldNotLook { .. } => vec![],
        }
    }

    #[test]
    fn row_prefix_keeps_only_the_rows_it_names() {
        let reg = table_with(Some("key-"), None, &[]);
        let text = lines("| key-a | 1 |\n| other | 2 |");
        let built = build(
            &reg,
            &crate::pattern_table::CompiledPatterns::default(),
            &[Input::Lines {
                path: "a.md",
                lines: &text,
            }],
        );
        assert_eq!(built.contains("key-a"), Some(true));
        assert_eq!(built.contains("other"), Some(false));
    }

    #[test]
    fn a_key_outside_key_pattern_is_malformed_and_one_inside_is_not() {
        let patterns = compiled(&[("cap", "key-[a-z]+")]);
        let reg = table_with(None, Some("cap"), &[]);
        let text = lines("| key-a | 1 |\n| key-a9x | 2 |\n| xkey-a | 3 |");
        let defects = defects_of(build(
            &reg,
            &patterns,
            &[Input::Lines {
                path: "a.md",
                lines: &text,
            }],
        ));
        // A full match, not a find: `key-a9x` and `xkey-a` each contain a hit.
        assert_eq!(
            defects,
            vec![
                Defect::Malformed(Witness {
                    path: String::from("a.md"),
                    line: Some(2)
                }),
                Defect::Malformed(Witness {
                    path: String::from("a.md"),
                    line: Some(3)
                }),
            ]
        );
    }

    #[test]
    fn a_patterned_column_checks_non_empty_cells_only() {
        let patterns = compiled(&[("hash", "blake3:[0-9a-f]+")]);
        let reg = table_with(None, None, &[("2", "hash")]);
        let text = lines("| k1 | blake3:ab |\n| k2 |  |\n| k3 | deadbeef |");
        let defects = defects_of(build(
            &reg,
            &patterns,
            &[Input::Lines {
                path: "a.md",
                lines: &text,
            }],
        ));
        assert_eq!(
            defects,
            vec![Defect::Malformed(Witness {
                path: String::from("a.md"),
                line: Some(3)
            })]
        );
    }

    fn citation(token: &str, path: &str) -> Citation {
        Citation {
            token: token.to_owned(),
            at: Witness {
                path: path.to_owned(),
                line: Some(1),
            },
        }
    }

    fn keys_at(pairs: &[(&str, &str)]) -> Built {
        let mut keys: BTreeMap<String, Vec<Witness>> = BTreeMap::new();
        for (key, path) in pairs {
            keys.entry((*key).to_owned()).or_default().push(Witness {
                path: (*path).to_owned(),
                line: None,
            });
        }
        Built::Keys {
            keys,
            defects: vec![],
        }
    }

    #[test]
    fn within_skips_tokens_outside_the_narrowing_set_only() {
        let target = keys_at(&[("key-a", "r.md")]);
        let within = keys_at(&[("key-a", "w.md"), ("key-b", "w.md")]);
        let refusals = resolve(
            &target,
            &[
                citation("key-a", "n.md"),
                citation("key-b", "n.md"),
                citation("other", "n.md"),
            ],
            Some(&within),
            None,
            false,
        );
        // `key-b` is in scope and unresolved; `other` is out of scope.
        assert_eq!(
            refusals,
            vec![Refusal::Unresolved(citation("key-b", "n.md"))]
        );
    }

    #[test]
    fn a_partition_admits_a_witness_in_the_same_partition() {
        let partition = regex::Regex::new("^ws/([^/]+)/").expect("test regex");
        let target = keys_at(&[("key-a", "ws/a/att.md")]);
        let refusals = resolve(
            &target,
            &[citation("key-a", "ws/a/n.md")],
            None,
            Some(&partition),
            false,
        );
        assert_eq!(refusals, vec![]);
    }

    #[test]
    fn validate_refuses_each_malformed_row() {
        let ok = table(2, false);
        assert!(validate(std::slice::from_ref(&ok)).is_ok());
        let mut blank = ok.clone();
        blank.id = String::from(" ");
        assert!(validate(&[blank]).is_err());
        assert!(validate(&[ok.clone(), ok.clone()]).is_err());
        let mut no_paths = ok.clone();
        no_paths.paths = vec![];
        assert!(validate(&[no_paths]).is_err());
        let mut blank_path = ok.clone();
        blank_path.paths = vec![String::from("a.md"), String::from(" ")];
        assert!(validate(&[blank_path]).is_err());
        for (key, width) in [(0, 2), (1, 0), (3, 2)] {
            let row = DeclaredRegister {
                source: Source::Table {
                    key,
                    width,
                    row_prefix: None,
                    key_pattern: None,
                    patterns: BTreeMap::new(),
                    unique: false,
                },
                ..ok.clone()
            };
            assert!(validate(&[row]).is_err(), "key {key} width {width}");
        }
        // `key == width` is the last column, and admissible.
        let last = DeclaredRegister {
            source: Source::Table {
                key: 2,
                width: 2,
                row_prefix: None,
                key_pattern: None,
                patterns: BTreeMap::new(),
                unique: false,
            },
            ..ok
        };
        assert!(validate(&[last]).is_ok());
    }

    #[test]
    fn a_token_is_joined_to_its_citers_directory_and_folded() {
        assert_eq!(joined("docs/a/b.md", "../c.md"), "docs/c.md");
        assert_eq!(joined("docs/b.md", "./c.md"), "docs/c.md");
        assert_eq!(joined("b.md", "c.md"), "c.md");
    }

    #[test]
    fn a_tree_register_keys_each_path_by_its_capture() {
        let reg = DeclaredRegister {
            id: String::from("tree"),
            paths: vec![String::from("att/*.md")],
            source: Source::Tree {
                pattern: String::from("cap"),
            },
        };
        let patterns = compiled(&[("cap", r"^att/([a-z]+)\.md$")]);
        let built = build(
            &reg,
            &patterns,
            &[Input::Path("att/key.md"), Input::Path("other/x.txt")],
        );
        assert_eq!(built.contains("key"), Some(true));
        assert_eq!(built.contains("x"), Some(false));
    }

    #[test]
    fn a_partition_is_the_first_capture_or_the_root() {
        let partition = regex::Regex::new("^ws/([^/]+)/").expect("test regex");
        assert_eq!(partition_of(Some(&partition), "ws/a/n.md"), "a");
        assert_eq!(partition_of(Some(&partition), "top.md"), "");
        assert_eq!(partition_of(None, "ws/a/n.md"), "");
    }

    #[test]
    fn inverse_refuses_only_the_keys_no_citation_names() {
        let target = keys_at(&[("key-a", "a.md"), ("key-b", "b.md")]);
        let refusals = resolve(&target, &[citation("key-a", "n.md")], None, None, true);
        assert_eq!(
            refusals,
            vec![Refusal::Uncited(Witness {
                path: String::from("b.md"),
                line: None,
            })]
        );
    }
}
