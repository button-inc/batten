//! The instruction-set token budget (CLOUD-50) — `batten policy budget`.
//!
//! An always-loaded instruction file is not a style question, it is a per-turn
//! tax: every agent pays its tokens on every turn whether or not a word of it
//! applies. A memory read at a trigger is the release valve, and moving a
//! section into one is a real reduction only if the destination is *not* itself
//! always loaded — which is why anything always-loaded is counted together, as
//! one set, against one budget.
//!
//! ## Tokens, by the counter the spill uses — never lines, never bytes
//!
//! Prose an agent reads is measured in `o200k` tokens by [`crate::o200k`]'s
//! compile-time table, the counter the capture spill judges a tool result by:
//! offline, exact for that vocabulary, and the one measure of what a reader
//! pays. A set carries one ceiling, `max_tokens`; there is no line or byte
//! ceiling, and whether one document arrives whole when read is the `doctrine`
//! preset's rule over `prospective.spills`, not a number here.
//!
//! "The content that actually loads" is load-bearing rather than fussy.
//! [`loaded`] strips YAML frontmatter and block-level HTML comments before
//! counting, because a host strips both before the file reaches a context
//! window. Counting raw bytes would tax the one construct that is already free,
//! so the gate could fail for a construct no agent pays for — a failure
//! unrelated to the content it claims to measure.
//!
//! ## A dead entry is an error, never a pass
//!
//! [`measure`] resolves each configured entry **on its own**. An entry matching
//! no file raises a [`UsageError`] (→ exit `1`) naming that entry, even when its
//! siblings match. The whole-set reading is what let one glob quietly contribute
//! nothing while the rest counted, and a budget that silently measures less than
//! it claims is a green that means nothing (CLOUD-298).
//!
//! ## Succession
//!
//! This module replaces `mise-tasks/context-budget.sh`, deleted in the same change.
//! Two gates counting the same surface by different rules is the drift a policy
//! engine must not model, so the shell task's `hk` wiring moved onto this verb
//! rather than running beside it.
//!
//! # Sets are named by the consumer, and `check` is where they bite
//!
//! `[budget.<name>]` is a **map**: the set name belongs to the repository
//! declaring it, and an engine field called `instructions` would be a
//! consumer-specific identifier in `crates/batten` (non-negotiable rule 1).
//!
//! Every declared set is evaluated by `batten check` as a non-spawning read
//! gate, producing an ordinary [`Finding`] rather than a private verdict path.
//! That is what makes a budget subject to the same waivers, `-J` shape, exit
//! contract and findings store as every other gate — `policy budget` is the
//! introspection surface, never the enforcement one. A gate that only reported
//! when asked is a gate nobody runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;
use serde::Serialize;

#[cfg(test)]
use crate::config_check::budget::validate;
use crate::config_model::{Budget, BudgetSet, EmbeddedDecl};
use crate::error::UsageError;
use crate::findings::Finding;
use crate::fsio::files::Files;
use crate::identity::{self, FindingKind, StoredIdentity};
use crate::selector::glob_match;
use crate::severity::RuleSeverity;
/// `o200k` tokens in already-[`loaded`] text, the spill's own counter.
#[must_use]
pub fn tokens(loaded: &str) -> usize {
    usize::try_from(crate::o200k::tokens(loaded)).unwrap_or(usize::MAX)
}

/// One measured file. Pointer-only: a path and its counts, never a byte of the
/// content that produced them (non-negotiable rule 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct FileCount {
    /// The repo-relative path, `/`-separated.
    pub path: String,
    /// `o200k` tokens over the loaded content.
    pub tokens: usize,
}

/// What [`measure`] found: the per-file counts, the totals, and the budgets they
/// were judged against.
///
/// Byte-stable for identical input — files are reported in sorted path order and
/// no field derives from the clock, the environment, or where the repository
/// lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Report {
    /// Which declared set this measures. The consumer's name, carried so a
    /// finding and a report row can say *which* budget was exceeded — with
    /// several sets declared, a count with no name is unactionable.
    pub name: String,
    /// The measured files, sorted by path.
    pub files: Vec<FileCount>,
    /// `o200k` tokens over the whole set.
    pub tokens: usize,
    /// The token ceiling this run was judged against.
    pub max_tokens: usize,
}

impl Report {
    /// Whether the set is over its token ceiling. The boundary is `<=`, so
    /// exactly at budget passes.
    #[must_use]
    pub fn over_budget(&self) -> bool {
        self.tokens > self.max_tokens
    }

    /// The one-line summary: the total and the budget it was judged against.
    /// Counts only.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "policy-budget {}: {} tokens of {}",
            self.name, self.tokens, self.max_tokens
        )
    }

    /// The rule id a violation of this budget is reported under.
    ///
    /// Namespaced by the table it came from, so a budget finding is never
    /// mistaken for a `[[rule]]` row's and two consumers' set names cannot
    /// collide with a rule id.
    #[must_use]
    pub fn rule_id(&self) -> String {
        format!("budget.{}", self.name)
    }

    /// This report as a finding, when it is over either bound.
    ///
    /// A real [`Finding`], not a bespoke channel: budgets then flow through the
    /// one funnel `check` and `enforce` share — waivers, `-J`, the exit contract
    /// and the findings store — instead of growing a second verdict path that
    /// would have to re-implement each of them.
    ///
    /// [`FindingKind::Scope`] is the honest kind: a budget is a whole-repo
    /// condition, not a span in a file, and its identity is `(scope, rule_id,
    /// set name)` — stable across the content edits that move the count, which
    /// is what lets a store recognise the same over-budget finding twice.
    ///
    /// Pointer-only: the path is the set name and the counts are counts. No
    /// measured file's content reaches it (rule 4).
    #[must_use]
    pub fn finding(&self) -> Option<Finding> {
        if !self.over_budget() {
            return None;
        }
        let rule = self.rule_id();
        let identity = StoredIdentity::new(
            FindingKind::Scope,
            identity::scope_fingerprint(&rule, &self.name),
        );
        Some(Finding {
            carried: Vec::new(),
            owner: None,
            rule,
            severity: RuleSeverity::Deny,
            path: self.name.clone(),
            line: None,
            identity,
            // Engine-produced (no `[[rule]]` row): re-measuring the set is the
            // check, and the fix is cutting instructions — prose a command cannot
            // write.
            check: crate::findings::Check::Reevaluate,
            remediation: Some(crate::findings::Remediation::NoFix(
                "cut instruction text until the set is under its budget".to_owned(),
            )),
            reason: None,
        })
    }
}

/// One budget set's verdict line, printed after its per-file rows where those
/// explain the verdict. Both boundaries are `<=`, so exactly at budget passes
/// and a clean run prints nothing at all.
///
/// Forwards to [`Report::summary`] rather than restating it: CLOUD-371 unifies which
/// types may reach the data channel, never what any of them renders.
impl crate::output::Line for Report {
    fn line(&self) -> String {
        Report::summary(self)
    }
}

impl FileCount {
    /// The per-file report line: a pointer and its counts.
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} {} tokens", self.path, self.tokens)
    }
}

/// One file's contribution to a budget set, printed only where it explains a
/// verdict — silence is the success signal on the human channel (§6).
///
/// Forwards to [`FileCount::line`] rather than restating it: CLOUD-371 unifies
/// which types may reach the data channel, never what any of them renders, so
/// the bytes here are the bytes this type already emitted.
impl crate::output::Line for FileCount {
    fn line(&self) -> String {
        FileCount::line(self)
    }
}

/// The content of `text` that actually reaches a context window: frontmatter
/// and block-level HTML comments removed.
///
/// Both constructs are dropped by the loader before injection, so both are free
/// and neither may be taxed here. Frontmatter is recognised only where it LEADS
/// the file, and a comment only where it opens at the start of a line — the
/// same two positions the shell gate this replaces recognised, so the
/// succession changes the *mechanism* and not the measured surface. Which
/// delimiters open a leading fence is `facts::split_frontmatter`'s to say and
/// is not restated here (see [`strip_frontmatter`]); this said "only a leading
/// `---` fence" until CLOUD-1886 widened that set, which is exactly the kind of
/// sentence a second authority leaves behind.
///
/// Implemented as a byte scan rather than a pattern match: the crate carries no
/// regex dependency by design, and `outputs.rs` sets the precedent that a
/// literal is enough.
#[must_use]
pub fn loaded(text: &str) -> String {
    strip_comments(strip_frontmatter(text))
}

/// Drop a leading frontmatter fence, if there is one.
///
/// **The fence rule is `facts::split_frontmatter`'s and not a second one here**
/// (CLOUD-1787). Both sides answer the same question — where does this file's
/// frontmatter end — and they answered it in two hand-rolled scans until
/// `Format::Markdown` needed the other half of the same split. Two spellings of
/// one rule is how a file gets taxed for bytes the loader drops, or read as a
/// document the loader counts.
///
/// Sharing it widened this side once already: a BOM, `\r\n` and a `...`
/// terminator are now recognised where the scan here saw only `---\n` …
/// `\n---\n`. CLOUD-1886 widens it again, to every delimiter a generator
/// actually emits. Both are corrections rather than drift — the loader drops
/// those fences too, so counting them was always over-taxing, and a file was
/// being charged for bytes no context window ever saw.
///
/// **One of the admitted forms can widen this the WRONG way, and it is recorded
/// rather than folded in.** The unfenced JSON form has no delimiter, so a
/// markdown file that genuinely opens at byte 0 with a JSON object stops being
/// charged for that object — an under-count, which is the direction this module
/// must never move. Three things bound it: the value must parse as an object,
/// no tracked file here opens that way, and a JSON sample in prose ordinarily
/// sits inside a code fence, so byte 0 is a backtick. If that ever stops being
/// enough, the narrowing belongs in `facts::split_json_object` — not in a
/// second fence rule here, which is the defect the paragraph above exists to
/// have fixed.
fn strip_frontmatter(text: &str) -> &str {
    match crate::facts::split_frontmatter(text) {
        Some(found) => found.body,
        None => text,
    }
}

/// Drop every block-level HTML comment: one opening at the start of a line,
/// through its first `-->` and the newline that follows it.
///
/// Line-anchored on purpose. An inline `<!-- … -->` inside a sentence is part of
/// the prose around it, and removing it would change the measured content in a
/// way the loader does not.
fn strip_comments(text: &str) -> String {
    const OPEN: &str = "<!--";
    const CLOSE: &str = "-->";

    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let Some(open) = find_line_anchored(rest, OPEN) else {
            kept.push_str(rest);
            return kept;
        };
        let Some(close) = rest[open..].find(CLOSE) else {
            // An unterminated comment is not a comment; the loader would inject
            // it verbatim, so it is counted verbatim.
            kept.push_str(rest);
            return kept;
        };
        kept.push_str(&rest[..open]);
        let mut after = open + close + CLOSE.len();
        if rest[after..].starts_with('\n') {
            after += 1;
        }
        rest = &rest[after..];
    }
}

/// The byte offset of the first `needle` that begins at the start of a line.
fn find_line_anchored(haystack: &str, needle: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(hit) = haystack[from..].find(needle) {
        let at = from + hit;
        if at == 0 || haystack.as_bytes()[at - 1] == b'\n' {
            return Some(at);
        }
        from = at + needle.len();
    }
    None
}

/// The string an [`EmbeddedDecl`] points at, or `None` when the key is absent,
/// null, or not a string.
///
/// The parser is chosen by extension, which makes the rule **total**: every path
/// either names a format the engine reads or is refused. TOML and JSON cost
/// nothing — both parsers are already vendored for the config loader and the
/// data channel — so supporting all three is cheaper than justifying why only
/// one consumer's format is readable.
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) naming the path when the extension is
/// unknown or the document does not parse. That refusal is the whole point: an
/// always-loaded surface the gate cannot read must never be reported as an empty
/// one, which is the same false green a dead glob produced (CLOUD-298).
fn embedded_value(
    files: &dyn Files,
    root: &Path,
    name: &str,
    decl: &EmbeddedDecl,
) -> Result<Option<String>> {
    let full = root.join(&decl.path);
    let text = match files.source_text(&full) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(UsageError::raise(format!(
                "budget.{name}: `{}` matches no file; a dead entry contributes nothing and must \
                 not pass as measured",
                decl.path
            )));
        }
        Err(error) => return Err(error.into()),
    };

    // Only the extension is trusted to name the format. Sniffing the content
    // would make an unparseable document look like a different format rather
    // than like the refusal it is.
    let extension = Path::new(&decl.path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default();
    let keys: Vec<&str> = decl.key.split('.').collect();
    let unreadable = |what: &str| {
        UsageError::raise(format!(
            "budget.{name}: `{}` is not readable as {what}; an uncountable surface must not read \
             as an empty one",
            decl.path
        ))
    };

    match extension {
        "yml" | "yaml" => {
            let docs =
                yaml_rust2::YamlLoader::load_from_str(&text).map_err(|_| unreadable("YAML"))?;
            // An empty document declares no keys — the same answer as a key that
            // is simply absent, and not a parse failure.
            let Some(doc) = docs.first() else {
                return Ok(None);
            };
            let mut node = doc;
            for key in keys {
                node = &node[key];
            }
            Ok(node.as_str().map(ToOwned::to_owned))
        }
        "toml" => {
            let value: toml::Value = toml::from_str(&text).map_err(|_| unreadable("TOML"))?;
            let mut node = &value;
            for key in keys {
                match node.get(key) {
                    Some(next) => node = next,
                    None => return Ok(None),
                }
            }
            Ok(node.as_str().map(ToOwned::to_owned))
        }
        "json" => {
            let value: batten_facts::json::Value =
                batten_facts::json::from_str(&text).map_err(|_| unreadable("JSON"))?;
            let mut node = &value;
            for key in keys {
                match node.get(key) {
                    Some(next) => node = next,
                    None => return Ok(None),
                }
            }
            Ok(node.as_str().map(ToOwned::to_owned))
        }
        _ => Err(UsageError::raise(format!(
            "budget.{name}: `{}` has no format this gate can read (expected .yml, .yaml, .toml or \
             .json); an uncountable surface must not read as an empty one",
            decl.path
        ))),
    }
}

/// Measure the configured instruction set under `root`.
///
/// # Errors
///
/// Returns a [`UsageError`] (→ exit `1`) when the configured set is empty, or
/// when any single entry matches no file — per entry, never per set, so a dead
/// glob cannot hide behind the entries that still count. An I/O failure while
/// walking or reading propagates as an internal error (→ exit `3`).
pub fn measure(
    env: &batten_ambient::host::HostEnv,
    store: &dyn Files,
    root: &Path,
    name: &str,
    budget: &BudgetSet,
) -> Result<Report> {
    if budget.files.is_empty() && budget.embedded.is_empty() {
        return Err(UsageError::raise(format!(
            "budget.{name}: neither `files` nor `embedded` declares an entry; a budget over \
             nothing is not a budget"
        )));
    }

    let tree = crate::git::tree_files_in(env, store, root)?;
    // A set, so two entries selecting the same file count it once — a budget is
    // over the content an agent loads, and it loads that file once.
    let mut selected = BTreeSet::new();
    for entry in &budget.files {
        let mut matched = tree
            .iter()
            .filter(|path| glob_match(entry, path))
            .peekable();
        if matched.peek().is_none() {
            return Err(UsageError::raise(format!(
                "budget.{name}: `{entry}` matches no file; a dead entry contributes nothing and \
                 must not pass as measured"
            )));
        }
        selected.extend(matched.cloned());
    }

    let mut files = Vec::with_capacity(selected.len());
    let mut total = 0;
    // `BTreeSet` iterates in sorted order, which is the fixed reporting order.
    for path in selected {
        let text = store.source_text(&root.join(&path))?;
        let file = FileCount {
            path,
            tokens: tokens(&loaded(&text)),
        };
        total += file.tokens;
        files.push(file);
    }

    for decl in &budget.embedded {
        let Some(value) = embedded_value(store, root, name, decl)? else {
            // Absent, null, or empty contributes nothing AND adds no row: a zero
            // row would report a surface as measured-and-free when there is
            // nothing there to measure.
            continue;
        };
        let loaded = loaded(&value);
        if loaded.is_empty() {
            continue;
        }
        let file = FileCount {
            // `path#key` so the counted set stays discoverable from the report:
            // a surface that IS counted names itself, and one that is not cannot
            // hide behind the total.
            path: format!("{}#{}", decl.path, decl.key),
            tokens: tokens(&loaded),
        };
        total += file.tokens;
        files.push(file);
    }

    // One sort over both kinds, so the report keeps its documented path order
    // whatever order the two loops produced.
    files.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(Report {
        name: name.to_owned(),
        files,
        tokens: total,
        max_tokens: budget.max_tokens,
    })
}

/// Measure every declared set, in name order.
///
/// An absent `[budget]` table measures nothing and is **not** an error here:
/// this is the form `check` calls, and a repository that declares no budget has
/// no budget to fail. That is the opposite reading from `policy budget`, whose
/// whole job is to report a measurement — a budget verb with no budget measured
/// nothing, and saying `0` there would be the false green the engine exists to
/// catch. Same absence, two honest readings, because the two callers are asking
/// different questions.
///
/// # Errors
///
/// Propagates [`measure`]'s errors for any declared set.
pub fn measure_all(
    env: &batten_ambient::host::HostEnv,
    files: &dyn Files,
    root: &Path,
    budget: Option<&Budget>,
) -> Result<Vec<Report>> {
    let Some(budget) = budget else {
        return Ok(Vec::new());
    };
    budget
        .sets()
        .map(|(name, set)| measure(env, files, root, name, set))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::fsio::files::FilesAt as _;
    #[cfg(test)]
    use std::fs;

    #[test]
    fn frontmatter_is_stripped_only_as_a_leading_fence() {
        assert_eq!(loaded("---\nname: x\n---\nbody\n"), "body\n");
        // A `---` that is not leading is a horizontal rule, and costs what it
        // costs.
        assert_eq!(
            loaded("body\n---\nname: x\n---\n"),
            "body\n---\nname: x\n---\n"
        );
        // An unterminated fence is not frontmatter.
        assert_eq!(loaded("---\nname: x\n"), "---\nname: x\n");
        // The three spellings the shared rule recognises that the scan here did
        // not (CLOUD-1787). Each was over-taxed before: the loader drops these
        // fences too, so counting them charged for bytes that never reach a
        // context window.
        //
        // Fails by: re-hand-rolling the fence scan in this module, which is how
        // the two readers disagreed about the same bytes in the first place.
        assert_eq!(loaded("\u{feff}---\nname: x\n---\nbody\n"), "body\n");
        assert_eq!(loaded("---\r\nname: x\r\n---\r\nbody\n"), "body\n");
        assert_eq!(loaded("---\nname: x\n...\nbody\n"), "body\n");
    }

    #[test]
    fn every_frontmatter_dialect_is_stripped_and_nothing_else_is() {
        // The widened set (CLOUD-1886), on the side that pays for it. A file
        // whose frontmatter is a `+++` fence was charged for its own metadata
        // until the shared rule learned the delimiter, which is over-taxing of
        // exactly the kind the entry above records for `...`.
        //
        // Fails by: re-hand-rolling the fence scan here so the two readers
        // disagree again — this module would then tax a `+++` fence that
        // `Format::Markdown` reads as a document, which is the disagreement in
        // its most confusing direction.
        assert_eq!(loaded("+++\nname = \"x\"\n+++\nbody\n"), "body\n");
        assert_eq!(loaded(";;;\n{\"name\": \"x\"}\n;;;\nbody\n"), "body\n");
        assert_eq!(loaded("---toml\nname = \"x\"\n---\nbody\n"), "body\n");
        assert_eq!(loaded("{\"name\": \"x\"}\nbody\n"), "body\n");
        // A `}` inside a string is where a brace counter stops and a parser does
        // not. Getting this wrong leaves half an object in the body, so the file
        // is charged for the tail of its own frontmatter.
        assert_eq!(loaded("{\"name\": \"}\"}\nbody\n"), "body\n");
        // And the asymmetries, from this side: a TOML fence is not closed by
        // YAML's `...`, and a tagged fence is not closed by its own tag. Both
        // are unterminated, so both cost what they cost.
        let unclosed = "+++\nname = \"x\"\n...\nbody\n";
        assert_eq!(loaded(unclosed), unclosed);
        let tagged = "---toml\nname = \"x\"\n---toml\nbody\n";
        assert_eq!(loaded(tagged), tagged);
        // The unfenced form is the only one with no delimiter, so it is the only
        // one that could claim bytes nobody offered. A leading value that is not
        // an object is prose and is charged for.
        let array = "[1, 2]\nbody\n";
        assert_eq!(loaded(array), array);
    }

    #[test]
    fn a_block_comment_is_free_and_an_inline_one_is_not() {
        assert_eq!(loaded("a\n<!-- note -->\nb\n"), "a\nb\n");
        assert_eq!(loaded("<!--\nmulti\nline\n-->\nb\n"), "b\n");
        // Inline: part of the prose around it, so it is counted.
        let inline = "text <!-- note --> more\n";
        assert_eq!(loaded(inline), inline);
    }

    #[test]
    fn an_unterminated_comment_is_counted_verbatim() {
        // The loader would inject it, so the gate must charge for it.
        let text = "a\n<!-- never closed\nb\n";
        assert_eq!(loaded(text), text);
    }

    #[test]
    fn the_count_is_the_spills_own_counter() {
        // The budget counts with the counter the spill judges by, so a set
        // within budget and a file under the spill threshold agree on the
        // number: never a bytes/4 estimate beside an `o200k` count.
        for text in ["", "kept\n", "fn main() { println!(\"hi\"); }\n"] {
            assert_eq!(
                tokens(text),
                usize::try_from(crate::o200k::tokens(text)).unwrap()
            );
        }
        assert!(tokens("one two") < tokens("one two three four five"));
    }

    #[test]
    fn stripped_constructs_cost_nothing() {
        let padded = format!("<!--\n{}\n-->\nkept\n", "x".repeat(10_000));
        assert_eq!(tokens(&loaded(&padded)), tokens("kept\n"));
    }

    #[test]
    fn the_boundary_is_less_than_or_equal() {
        let at = Report {
            name: "instructions".to_owned(),
            files: Vec::new(),
            tokens: 100,
            max_tokens: 100,
        };
        assert!(!at.over_budget(), "exactly at budget is within budget");
        let over = Report { tokens: 101, ..at };
        assert!(over.over_budget());
    }

    fn budget_of(name: &str) -> Budget {
        Budget(
            [(
                name.to_owned(),
                BudgetSet {
                    files: vec!["AGENTS.md".to_owned()],
                    max_tokens: 1,
                    embedded: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        )
    }

    #[test]
    fn a_budget_table_declaring_no_budget_is_refused() {
        let err = validate(Some(&Budget(BTreeMap::new()))).unwrap_err();
        assert!(err.downcast_ref::<UsageError>().is_some());
        assert!(validate(None).is_ok());
        assert!(validate(Some(&budget_of("instructions"))).is_ok());
    }

    #[test]
    fn a_set_name_is_the_consumers_and_the_engine_carries_none() {
        // Rule 1: the engine must hold no consumer-specific identifier. Any name
        // works, because the table is a map rather than a field per set — before
        // this, a second consumer's budget needed an engine change.
        for name in ["instructions", "prompts", "whatever-they-call-it"] {
            let budget = budget_of(name);
            assert!(validate(Some(&budget)).is_ok());
            let (declared, _) = budget.sets().next().unwrap();
            assert_eq!(declared, name);
        }
    }

    #[test]
    fn an_over_budget_report_is_an_ordinary_finding_naming_its_set() {
        // Budgets bite through `check` as a normal finding, which is what makes
        // them waivable and puts them in `-J` and the store for free.
        let within = Report {
            name: "instructions".to_owned(),
            files: Vec::new(),
            tokens: 10,
            max_tokens: 100,
        };
        assert!(
            within.finding().is_none(),
            "a set within budget produces no finding"
        );

        let over = Report {
            tokens: 101,
            ..within.clone()
        };
        let finding = over.finding().expect("over budget produces a finding");
        assert_eq!(finding.rule, "budget.instructions");
        assert_eq!(finding.severity, RuleSeverity::Deny);
        assert_eq!(
            finding.path, "instructions",
            "the pointer is the set name, never a measured file's content"
        );
        assert_eq!(finding.line, None);

        // Identity is over the set, not the counts: the same over-budget set is
        // one finding across the edits that move the number.
        let worse = Report {
            tokens: 5_000,
            ..over.clone()
        };
        assert_eq!(
            worse.finding().unwrap().identity,
            finding.identity,
            "a bigger overrun is the same finding, not a new one"
        );

        // A different set is a different finding.
        let other = Report {
            name: "prompts".to_owned(),
            ..over
        };
        assert_ne!(other.finding().unwrap().identity, finding.identity);
    }

    #[test]
    fn measuring_no_declared_budget_is_empty_for_check_and_never_an_error() {
        // `check`'s reading of the absent table: a repository that declares no
        // budget has no budget to fail. `policy budget` reads the same absence
        // as a usage error, because a report that measured nothing must not
        // print `0` — two callers, two honest readings.
        assert!(
            measure_all(
                &batten_ambient::host::HostEnv::default(),
                &crate::fsio::memory::Memory::new(),
                &crate::fixture_root::fixture_root(
                    "measuring_no_declared_budget_is_empty_for_check_and_never_an_error"
                ),
                None
            )
            .unwrap()
            .is_empty()
        );
    }

    /// Fails by: the summary, or either `Line` forward, rendering anything
    /// but its exact bytes.
    #[test]
    fn the_report_lines_render_their_exact_bytes() {
        let report = Report {
            name: "instructions".to_owned(),
            files: Vec::new(),
            tokens: 12,
            max_tokens: 100,
        };
        let summary = "policy-budget instructions: 12 tokens of 100";
        assert_eq!(report.summary(), summary);
        assert_eq!(crate::output::Line::line(&report), summary);
        let file = FileCount {
            path: "AGENTS.md".to_owned(),
            tokens: 7,
        };
        assert_eq!(FileCount::line(&file), "AGENTS.md 7 tokens");
        assert_eq!(crate::output::Line::line(&file), "AGENTS.md 7 tokens");
    }

    /// A comment opener mid-line is skipped and the search resumes just past
    /// it, so the line-anchored one after it is the one stripped.
    ///
    /// Fails by: the hit offset or the resume offset multiplied rather than
    /// added — the first anchors a mid-line opener at byte 0, the second
    /// resumes past the anchored opener and strips nothing.
    #[test]
    fn a_mid_line_opener_is_skipped_for_the_anchored_one_after_it() {
        assert_eq!(find_line_anchored("ab<!--\n<!-- x -->\n", "<!--"), Some(7));
        assert_eq!(loaded("ab<!--\n<!-- x -->\nc\n"), "ab<!--\nc\n");
    }

    /// Fails by: the byte divisor replaced, or the estimate a constant.
    #[test]
    fn a_byte_count_estimates_by_the_same_divisor() {
        assert_eq!(crate::token_estimate::estimate_tokens_over(0), 0);
        assert_eq!(crate::token_estimate::estimate_tokens_over(9), 2);
        assert_eq!(crate::token_estimate::estimate_tokens_over(12), 3);
    }

    /// A BUDGET LISTS THE TREE UNDER THE RUN'S ENVIRONMENT (27 Dec, CLOUD-2904
    /// AU30): in a lap tree the index is the listing, so an untracked file is
    /// not measured; a run fenced above the checkout finds no lap and walks.
    ///
    /// Fails by: `measure` listing the tree under the process slot — the
    /// fenced run still finds the lap and answers from its index.
    #[test]
    fn a_budget_lists_the_tree_under_the_runs_ceiling() {
        let dir = crate::scratch::scratch("budget-measure-ceiling");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let nested = dir.join("a").join("b");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("c.md"), "tracked\n").unwrap();
        crate::gitwrite::commit_paths(&dir, &["a/b/c.md".to_owned()], "chore: seed").unwrap();
        fs::write(nested.join("u.md"), "untracked\n").unwrap();
        fs::write(
            dir.join(".git").join(crate::git::MARKER),
            "running 0000000 /owner\n",
        )
        .unwrap();
        let set = BudgetSet {
            files: vec!["*.md".to_owned()],
            max_tokens: 1_000,
            embedded: Vec::new(),
        };
        let listed = |env: &batten_ambient::host::HostEnv| -> Vec<String> {
            measure(env, &crate::fsio::disk::Disk, &nested, "set", &set)
                .unwrap()
                .files
                .into_iter()
                .map(|file| file.path)
                .collect()
        };
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            dir.join("a").display().to_string(),
        );
        assert_eq!(
            listed(&fenced),
            ["c.md", "u.md"],
            "a run fenced above the checkout finds no lap and walks"
        );
        assert_eq!(
            listed(&open),
            ["c.md"],
            "the premise: in the lap the index is the listing"
        );
    }

    /// Both loops sum into the totals, and every embedded format is read.
    ///
    /// Fails by: a `+=` over the file or the embedded totals replaced, a format
    /// arm deleted (it then reads as unknown and refuses), or the embedded
    /// value answered as a constant.
    #[test]
    fn files_and_every_embedded_format_sum_into_the_totals() {
        let memory = batten_fsio::memory::Memory::new();
        let dir = memory.scratch("budget-measure-totals");
        memory.write_at(dir.join("a.md"), "12345678\n").unwrap();
        memory
            .write_at(dir.join("b.md"), "abcdefghijkl\nx\n")
            .unwrap();
        memory
            .write_at(
                dir.join("c.json"),
                "{\"k\": {\"v\": \"line one\\nline two\\n\"}}",
            )
            .unwrap();
        memory
            .write_at(dir.join("d.toml"), "[a]\nb = \"abcdefgh\"\n")
            .unwrap();
        memory
            .write_at(dir.join("e.yaml"), "x:\n  y: abcdefghijkl\n")
            .unwrap();
        let embedded = |path: &str, key: &str| EmbeddedDecl {
            path: path.to_owned(),
            key: key.to_owned(),
        };
        let set = BudgetSet {
            files: vec!["a.md".to_owned(), "b.md".to_owned()],
            max_tokens: 1_000,
            embedded: vec![
                embedded("c.json", "k.v"),
                embedded("d.toml", "a.b"),
                embedded("e.yaml", "x.y"),
            ],
        };
        let report = measure(
            &batten_ambient::host::HostEnv::default(),
            &memory,
            &dir,
            "set",
            &set,
        )
        .unwrap();
        let rows: Vec<(&str, usize)> = report
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.tokens))
            .collect();
        // Each row is the counter over exactly the text that member loads.
        let expected = [
            ("a.md", tokens("12345678\n")),
            ("b.md", tokens("abcdefghijkl\nx\n")),
            ("c.json#k.v", tokens("line one\nline two\n")),
            ("d.toml#a.b", tokens("abcdefgh")),
            ("e.yaml#x.y", tokens("abcdefghijkl")),
        ];
        assert_eq!(rows, expected);
        assert!(expected.iter().all(|&(_, counted)| counted > 0));
        assert_eq!(
            report.tokens,
            expected.iter().map(|&(_, counted)| counted).sum::<usize>()
        );
    }

    /// A missing embedded file is a usage error; any other read failure is not.
    ///
    /// Fails by: the `NotFound` guard answered as a constant or inverted — a
    /// dead entry then escapes as an internal error, or an unreadable one is
    /// misreported as a dead entry.
    #[test]
    fn only_a_missing_embedded_file_is_a_dead_entry() {
        let files = crate::fsio::memory::Memory::new();
        let dir = Path::new("/repo");
        files.create_dir_all(&dir.join("dir.json")).unwrap();
        let decl = |path: &str| EmbeddedDecl {
            path: path.to_owned(),
            key: "k".to_owned(),
        };
        let missing = embedded_value(&files, dir, "set", &decl("absent.json")).unwrap_err();
        assert!(missing.downcast_ref::<UsageError>().is_some());
        assert!(missing.to_string().contains("matches no file"));
        let directory = embedded_value(&files, dir, "set", &decl("dir.json")).unwrap_err();
        assert!(directory.downcast_ref::<UsageError>().is_none());
    }

    /// Fails by: a call that holds a measure counted as growing it.
    #[test]
    fn only_a_strictly_larger_projection_grew() {
        assert!(grew(5, 6));
        assert!(!grew(5, 5));
        assert!(!grew(5, 4));
    }

    /// Fails by: any one member, the current text or the projection dropped
    /// from, or combined other than by sum into, the set's totals.
    #[test]
    fn a_projection_totals_every_member_with_each_side_of_the_call() {
        let set = BudgetSet {
            files: vec!["a.md".to_owned()],
            max_tokens: 1_000,
            embedded: vec![],
        };
        let counted = |text: &str| tokens(&loaded(text));
        let members = BTreeMap::from([
            ("b.md".to_owned(), "aaaaaaaaaaaa\n".to_owned()),
            ("c.md".to_owned(), "bbbbbbbbbbbbbbbb\nc\n".to_owned()),
        ]);
        let (current, projected) = ("dddddddd\n", "eeeeeeeeeeeeeeeeeeee\nf\ng\n");
        let parts = [
            counted("aaaaaaaaaaaa\n"),
            counted("bbbbbbbbbbbbbbbb\nc\n"),
            counted(current),
            counted(projected),
        ];
        assert!(parts.iter().all(|&counted| counted > 0));
        let others = parts[0] + parts[1];
        let measure = project("set", &set, Some(current), projected, Some(&members));
        assert_eq!(measure.totals, Some((others + parts[2], others + parts[3])));
    }
}

// --- CLOUD-2661: a budget judged at the call --------------------------------

/// Whether a `files` entry names one path rather than a pattern: none of the
/// characters globset treats as syntax.
#[must_use]
pub fn literal_entry(entry: &str) -> bool {
    !entry.contains(['*', '?', '[', '{', '\\'])
}

/// Whether a measure grew: a call that holds or shrinks an over-budget set is
/// its repair, and refusing it would wedge the agent.
#[must_use]
pub const fn grew(current: usize, projected: usize) -> bool {
    projected > current
}

/// One set's measures before and after a call, as [`project`] counted them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallMeasure {
    /// The set's name, `<name>` in `[budget.<name>]`.
    pub name: String,
    /// The set's tokens at current and projected, or `None` where the totals
    /// cannot be judged at the call (a glob, an `embedded` entry, or a member
    /// that could not be read).
    pub totals: Option<(usize, usize)>,
    /// The set's token ceiling.
    pub max_tokens: usize,
}

/// Measure a set at a call that writes `target`: `current` its text now
/// (`None` where it does not exist), `projected` the text the call lands, and
/// `members` every OTHER member's text, or `None` where the totals cannot be
/// judged. Counted as [`measure`] counts, over [`loaded`] text.
#[must_use]
pub fn project(
    name: &str,
    set: &BudgetSet,
    current: Option<&str>,
    projected: &str,
    members: Option<&BTreeMap<String, String>>,
) -> CallMeasure {
    let counts = |text: &str| tokens(&loaded(text));
    let before = counts(current.unwrap_or(""));
    let after = counts(projected);
    let totals = members.map(|members| {
        let others: usize = members.values().map(|text| counts(text)).sum();
        (others + before, others + after)
    });
    CallMeasure {
        name: name.to_owned(),
        totals,
        max_tokens: set.max_tokens,
    }
}

/// The token ceiling the call breaches AND grows past, as (projected, max).
#[must_use]
pub fn breach(measure: &CallMeasure) -> Option<(usize, usize)> {
    let (current, projected) = measure.totals?;
    (projected > measure.max_tokens && grew(current, projected))
        .then_some((projected, measure.max_tokens))
}
