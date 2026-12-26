//! One compiled glob over repo-relative paths: the selector every rule, the
//! tree walk and the move-aware gates match through, kept in a leaf
//! (CLOUD-2789).

use crate::error::UsageError;

/// One compiled glob, matched against repo-relative `/`-separated paths
/// (CLOUD-214).
///
/// [`globset`] rather than a hand-rolled matcher: the replaced one backtracked
/// over every `**` split point — exponential on a pattern with several — and
/// knew only `*`, `?` and `**`, so a consumer had no character classes, no
/// braces and no way to say "not this". Adopting the matcher ripgrep already
/// ships is the wrap-don't-rebuild directive applied to the one thing every rule
/// runs through.
///
/// **Compiled once, matched many.** A pattern is parsed when the rule loads, not
/// once per candidate path, which is what keeps the selection linear in the size
/// of the tree rather than in tree × pattern-length.
///
/// # Semantics, pinned rather than inherited
///
/// `literal_separator(true)` is the one non-default setting and it is
/// load-bearing: without it `*` crosses `/`, so `*.rs` would select every Rust
/// file at every depth and a rule scoped to one directory would silently widen.
/// Widening is the single direction a policy engine may never drift, and
/// `rules::tests::glob_semantics_are_pinned_at_the_shipped_patterns` is what
/// holds it.
///
/// **Parsed at load, compiled at first match** (CLOUD-2315). A malformed glob is
/// still refused when the rule loads, because parsing is what refuses it; the
/// regex a match runs is built the first time something asks. The hook loads
/// ~108 selectors per call and matches a handful, and compiling every one was
/// 14% of the instructions a warm call ran.
#[derive(Debug, Clone)]
pub struct Selector {
    /// Carries the pattern as written too (`Glob::glob`), so there is no
    /// second copy of it here.
    glob: globset::Glob,
    matcher: std::sync::OnceLock<globset::GlobMatcher>,
    /// The pattern holds no [`GLOB_SYNTAX`], decided once at construction: the
    /// scan run on every match was 1.4M Ir of a 46M `ci_parity` case
    /// (CLOUD-2904).
    literal: bool,
}

impl Selector {
    /// Compile `pattern`.
    ///
    /// # Errors
    ///
    /// Returns a [`UsageError`] (→ exit `1`) for a pattern `globset` cannot
    /// parse — an unclosed character class, a stray `**` inside a component.
    /// A malformed glob is bad config, and refusing it at load is what stops it
    /// reaching a run as a rule that quietly selects nothing.
    pub fn new(pattern: &str) -> anyhow::Result<Self> {
        let glob = globset::GlobBuilder::new(pattern)
            // See the type's doc comment: without this, `*` crosses `/` and
            // every rule's scope widens.
            .literal_separator(true)
            .build()
            .map_err(|err| UsageError::raise(format!("glob `{pattern}` is not valid: {err}")))?;
        Ok(Selector {
            glob,
            matcher: std::sync::OnceLock::new(),
            literal: !pattern.contains(GLOB_SYNTAX),
        })
    }

    /// Whether `path` — repo-relative, `/`-separated — is selected.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        // A PATTERN WITH NO GLOB SYNTAX SELECTS ITSELF (CLOUD-2904): globset's
        // own literal strategy is an exact comparison, so equality answers as
        // the compiled matcher would without building a regex. Most declared
        // sources are plain paths (`tools.toml`, `hooks.cfg`), and compiling them
        // was 10% of a warm `ci_parity` case (callgrind, 12 Dec).
        if self.literal {
            return path == self.glob.glob();
        }
        self.matcher
            .get_or_init(|| compiled(&self.glob))
            .is_match(path)
    }

    /// The pattern this was compiled from, as the consumer wrote it.
    #[must_use]
    pub fn pattern(&self) -> &str {
        self.glob.glob()
    }
}

/// Every character globset reads as syntax rather than as itself. A pattern
/// holding none of them is a literal path.
const GLOB_SYNTAX: [char; 7] = ['*', '?', '[', ']', '{', '}', '\\'];

/// `glob`'s matcher, compiled once per process per pattern (CLOUD-2904).
///
/// A selector is rebuilt each time a row's sources are read, so the lazy
/// matcher above compiled the same pattern again on every evaluation: 16
/// compiles, 19% of a warm `ci_parity` case (callgrind, 12 Dec). A compiled
/// matcher is a function of the pattern alone (`literal_separator` is fixed in
/// [`Selector::new`]), and it is shared by reference count, so a hit costs a
/// map lookup and a clone. Bounded by the distinct patterns a config declares.
fn compiled(glob: &globset::Glob) -> globset::GlobMatcher {
    // PROCESS-WIDE: a pure compile keyed by the pattern alone; any run asking for that pattern is owed this matcher
    static COMPILED: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, globset::GlobMatcher>>,
    > = std::sync::LazyLock::new(Default::default);
    let pattern = glob.glob();
    if let Some(matcher) = COMPILED
        .lock()
        .ok()
        .and_then(|held| held.get(pattern).cloned())
    {
        return matcher;
    }
    let matcher = glob.compile_matcher();
    if let Ok(mut held) = COMPILED.lock() {
        held.insert(pattern.to_owned(), matcher.clone());
    }
    matcher
}

/// Two selectors are the same selector when they came from the same pattern.
///
/// Hand-written because a compiled matcher has no equality of its own, and
/// stated over the pattern rather than derived so the compiled form stays an
/// implementation detail: a `rules::PathSet` comparison is a comparison of the
/// config that built it.
impl PartialEq for Selector {
    fn eq(&self, other: &Self) -> bool {
        self.pattern() == other.pattern()
    }
}

impl Eq for Selector {}

/// Match a `/`-separated glob against a `/`-separated path, compiling the
/// pattern for this one call.
///
/// The convenience form, for a caller holding a single pattern and a single
/// path. A caller testing many paths against one pattern must build a
/// [`Selector`] instead — compiling per call is the cost this type exists to
/// avoid.
///
/// A pattern that does not compile matches **nothing**, which is the safe
/// direction: it can only ever produce fewer findings than the consumer asked
/// for, never more. It is also unreachable for a rule, because the rule loader
/// refuses a malformed `glob` at load, where the diagnostic names the row.
#[must_use]
pub fn glob_match(pattern: &str, path: &str) -> bool {
    Selector::new(pattern).is_ok_and(|selector| selector.matches(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails by: the literal fast path answering a path the compiled matcher
    /// answers differently — a case change, a `./` prefix, a trailing slash, a
    /// parent or child directory (CLOUD-2904).
    #[test]
    fn a_literal_pattern_matches_exactly_as_its_compiled_glob() {
        let patterns = [
            "tools.toml",
            "crates/batten/src/lib.rs",
            "hooks.cfg",
            ".config",
        ];
        let paths = [
            "tools.toml",
            "Tools.toml",
            "./tools.toml",
            "tools.toml/",
            "a/tools.toml",
            "crates/batten/src/lib.rs",
            "crates/batten/src",
            "crates/batten/src/lib.rs/x",
            "hooks.cfg",
            ".config",
            ".config/flows/ci.yml",
            "",
        ];
        for pattern in patterns {
            assert!(
                !pattern.contains(GLOB_SYNTAX),
                "{pattern} takes the fast path"
            );
            let Ok(selector) = Selector::new(pattern) else {
                panic!("{pattern} compiles as a selector");
            };
            let compiled = selector.glob.compile_matcher();
            for path in paths {
                assert_eq!(
                    selector.matches(path),
                    compiled.is_match(path),
                    "{pattern} against {path}"
                );
            }
        }
    }
}
