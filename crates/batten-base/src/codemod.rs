//! Lossless Rust rewrites, the substrate a Rust `fix` writes through (CLOUD-1580).
//!
//! # Why this exists
//!
//! A class-2 security remedy is a one-line migration from a retired form to the
//! correct one: `OsRng.gen()` to `.random()`, `#[allow]` to `#[expect]`. A `fix`
//! that makes one must write the file back with every comment, string literal
//! and indent intact. Every byte-splicing or pattern-only rewriter measured on
//! the row fails that: a text match for `.gen(` hits a doc comment or a string
//! literal before it reaches the call. `ra_ap_syntax`'s rowan CST prints back
//! byte-identical outside the edit, so an edit made on the tree changes exactly
//! the token it names.
//!
//! # The contract
//!
//! **Output differs from input only at the edited tokens.** An input with nothing
//! to edit returns byte-identical. Input the parser reports errors over is
//! **could-not-look**, never a silent no-op: a codemod over a tree it did not
//! understand is a confident wrong rewrite, and `errors()` is what lets this one
//! abstain instead.
//!
//! **The edition is a required input**, with no default. The same source can
//! parse cleanly under one edition and fail under another: `gen` is a keyword
//! in 2024, which is why `rand` renamed the method. A default edition would
//! quietly choose which of those two answers a caller gets.
//!
//! # Effect
//!
//! Pure: text in, text out, no IO. A `fix` running under `enforce` writes the
//! result, and parsing alone is a read. This module reaches nothing else in the
//! crate.

use std::collections::BTreeSet;
use std::fmt;

use ra_ap_syntax::ast::HasArgList as _;
use ra_ap_syntax::ast::HasModuleItem as _;
use ra_ap_syntax::ast::HasName as _;
use ra_ap_syntax::syntax_editor::{SyntaxEdit, SyntaxEditor};
use ra_ap_syntax::{AstNode as _, ast};

/// The Rust edition a source is parsed under. There is deliberately no
/// `Default`: see the module doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edition {
    /// Rust 2015.
    E2015,
    /// Rust 2018.
    E2018,
    /// Rust 2021.
    E2021,
    /// Rust 2024.
    E2024,
}

impl Edition {
    fn parser(self) -> ra_ap_syntax::Edition {
        match self {
            Self::E2015 => ra_ap_syntax::Edition::Edition2015,
            Self::E2018 => ra_ap_syntax::Edition::Edition2018,
            Self::E2021 => ra_ap_syntax::Edition::Edition2021,
            Self::E2024 => ra_ap_syntax::Edition::Edition2024,
        }
    }
}

/// The parser reported errors, so the codemod declined to rewrite the source.
///
/// Carries a count rather than the messages: output is a pointer, never the
/// payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CouldNotLook {
    /// How many errors the parser reported.
    pub errors: usize,
}

impl fmt::Display for CouldNotLook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the source does not parse ({} error(s)), so no rewrite was attempted",
            self.errors
        )
    }
}

impl std::error::Error for CouldNotLook {}

/// Rename every method call named `from` to `to`, and nothing else.
///
/// Only a method-call's own name is matched, so `from` inside a comment, a
/// string literal, a path or a longer identifier (`gen_range` for `gen`) is
/// left alone.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn rename_method_calls(
    source: &str,
    edition: Edition,
    from: &str,
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let targets: Vec<ast::NameRef> = root
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter_map(|call| call.name_ref())
        .filter(|name| name.text() == from)
        .collect();
    if targets.is_empty() {
        return Ok(source.to_owned());
    }
    let edited = render(&edit(root, &targets, to));
    Ok(edited)
}

/// Redirect every call whose callee is one of `from`'s paths to `to`, and
/// nothing else (CLOUD-2692): `fs::read_to_string(x)` becomes
/// `crate::io::read_to_string(x)`, arguments untouched.
///
/// Only a call expression's own callee path is matched, compared as written
/// with whitespace removed. A path in a `use`, a comment, a string literal, a
/// longer path (`fs::read_to_string_lossy`) or a method call of the same name
/// is left alone. With `within` non-empty, only calls inside a function of
/// one of those names are redirected.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn redirect_calls_within(
    source: &str,
    edition: Edition,
    (from, to): (&[&str], &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let targets: Vec<ast::Path> = root
        .descendants()
        .filter_map(ast::CallExpr::cast)
        .filter_map(|call| match call.expr()? {
            ast::Expr::PathExpr(callee) => callee.path(),
            _ => None,
        })
        .filter(|path| {
            let written: String = path
                .syntax()
                .text()
                .to_string()
                .split_whitespace()
                .collect();
            from.contains(&written.as_str())
        })
        .collect();
    // INSIDE A MACRO'S ARGUMENTS TOO. A macro call's arguments are a token tree,
    // not expressions, so the call-expression match above cannot see
    // `assert_eq!(fs::read_to_string(p)…)`. There the match is the token run
    // that spells a `from` path, followed by `(`, and the edit is that run's
    // byte range, so every other byte of the macro is kept.
    let mut ranges: Vec<std::ops::Range<usize>> = targets
        .iter()
        .map(|path| {
            let range = path.syntax().text_range();
            usize::from(range.start())..usize::from(range.end())
        })
        .collect();
    for tree in root.descendants().filter_map(ast::TokenTree::cast) {
        // Direct children only: a nested tree is visited on its own, and here
        // it stands as its opening delimiter, which is how a call's `(p)`
        // follows its path inside a macro.
        let tokens: Vec<(String, ra_ap_syntax::TextRange)> = tree
            .syntax()
            .children_with_tokens()
            .filter_map(|child| match child {
                ra_ap_syntax::NodeOrToken::Token(token) => (!token.kind().is_trivia())
                    .then(|| (token.text().to_owned(), token.text_range())),
                ra_ap_syntax::NodeOrToken::Node(node) => node
                    .first_token()
                    .map(|open| (open.text().to_owned(), node.text_range())),
            })
            .collect();
        for path in from {
            for start in 0..tokens.len() {
                // The run is the tokens whose texts concatenate to the path,
                // however the lexer split its `::`.
                let mut spelled = String::new();
                let mut end = start;
                while end < tokens.len() && spelled.len() < path.len() {
                    spelled.push_str(&tokens[end].0);
                    end += 1;
                }
                if spelled != *path || end >= tokens.len() || tokens[end].0 != "(" {
                    continue;
                }
                // Not the tail of a longer path (`x::fs::read`) or a method.
                let preceded = start
                    .checked_sub(1)
                    .is_some_and(|before| matches!(tokens[before].0.as_str(), ":" | "::" | "."));
                if !preceded {
                    let first = tokens[start].1.start();
                    let last = tokens[end - 1].1.end();
                    ranges.push(usize::from(first)..usize::from(last));
                }
            }
        }
    }
    // ONLY INSIDE THE FUNCTIONS NAMED, where any are: a rewrite that holds for
    // some cases of a file and not others (a case whose subject is a killed
    // process keeps its real host) names the ones it moves.
    if !within.is_empty() {
        let spans: Vec<std::ops::Range<usize>> = root
            .descendants()
            .filter_map(ast::Fn::cast)
            .filter(|function| {
                ast::HasName::name(function)
                    .is_some_and(|name| within.contains(&name.text().to_string().as_str()))
            })
            .map(|function| {
                let range = function.syntax().text_range();
                usize::from(range.start())..usize::from(range.end())
            })
            .collect();
        ranges.retain(|range| {
            spans
                .iter()
                .any(|span| span.start <= range.start && range.end <= span.end)
        });
    }
    if ranges.is_empty() {
        return Ok(source.to_owned());
    }
    // Spliced from the end, so each range's offsets still hold when it is cut.
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    ranges.dedup();
    let mut edited = source.to_owned();
    for range in ranges {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Turn every argument-less method call `recv.m()`, `m` one of `methods`,
/// into `{to}m(&recv)` (#1276 AU31): `path.exists()` becomes
/// `files.exists(&path)`, a question the disk answered asked of the seam the
/// function holds.
///
/// Only a method call with no arguments and no turbofish is matched; a call
/// with arguments, a free function or path of the same name, a string, a
/// comment and a macro's tokens are left alone. With `within` non-empty, only
/// calls inside a function of one of those names are rewritten. A receiver
/// that is itself a borrow (`&p`) is passed as written.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn method_to_call(
    source: &str,
    edition: Edition,
    (methods, to): (&[&str], &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let spans: Vec<std::ops::Range<usize>> = root
        .descendants()
        .filter_map(ast::Fn::cast)
        .filter(|function| {
            ast::HasName::name(function)
                .is_some_and(|name| within.contains(&name.text().to_string().as_str()))
        })
        .map(|function| {
            let range = function.syntax().text_range();
            usize::from(range.start())..usize::from(range.end())
        })
        .collect();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = root
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter_map(|call| {
            let name = call.name_ref()?;
            let method = name.text().to_string();
            if !methods.contains(&method.as_str())
                || ast::HasGenericArgs::generic_arg_list(&call).is_some()
                || call.arg_list()?.args().next().is_some()
            {
                return None;
            }
            let receiver = call.receiver()?;
            let range = call.syntax().text_range();
            let range = usize::from(range.start())..usize::from(range.end());
            let inside = within.is_empty()
                || spans
                    .iter()
                    .any(|span| span.start <= range.start && range.end <= span.end);
            if !inside {
                return None;
            }
            // `(&p).is_dir()` passes `&p`: the parentheses were only there so
            // the borrow could take a method.
            let receiver = match receiver {
                ast::Expr::ParenExpr(paren) => match paren.expr() {
                    Some(inner @ ast::Expr::RefExpr(_)) => inner,
                    _ => ast::Expr::ParenExpr(paren),
                },
                other => other,
            };
            let receiver = receiver.syntax().text().to_string();
            let borrowed = if receiver.starts_with('&') {
                receiver
            } else {
                format!("&{receiver}")
            };
            Some((range, format!("{to}{method}({borrowed})")))
        })
        .collect();
    if edits.is_empty() {
        return Ok(source.to_owned());
    }
    // AN OUTER CALL HOLDING AN INNER ONE (`a.exists().then(…)` never, but
    // `p.parent().unwrap().is_dir()` with `parent` listed) is cut from the end,
    // and a range inside one already cut is dropped, so offsets hold.
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    let mut cut: Option<std::ops::Range<usize>> = None;
    for (range, text) in edits {
        if cut
            .as_ref()
            .is_some_and(|outer| outer.start <= range.start && range.end <= outer.end)
        {
            continue;
        }
        edited.replace_range(range.clone(), &text);
        cut = Some(range);
    }
    Ok(edited)
}

/// [`method_to_call`] for the calls inside a macro's arguments (schema 1.29):
/// `assert!(!p.exists())` becomes `assert!(!files.exists(&p))`. The parser
/// keeps those as tokens, so the receiver is read back from the method's dot:
/// names, paths, field and method chains, calls, indexing, `?` and a
/// parenthesised group, up to the operator, comma or keyword before it. A
/// receiver holding anything else is left.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn method_to_call_in_macros(
    source: &str,
    edition: Edition,
    (methods, to): (&[&str], &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    use ra_ap_syntax::SyntaxKind;
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let inside = |node: &ra_ap_syntax::SyntaxNode| {
        within.is_empty()
            || node
                .ancestors()
                .find_map(ast::Fn::cast)
                .and_then(|function| ast::HasName::name(&function))
                .is_some_and(|function| within.contains(&function.text().to_string().as_str()))
    };
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for tree in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::TokenTree::cast)
        .filter(|tree| inside(tree.syntax()))
    {
        let items: Vec<ra_ap_syntax::SyntaxElement> = tree
            .syntax()
            .children_with_tokens()
            .filter(|item| item.kind() != SyntaxKind::WHITESPACE)
            .collect();
        for (at, window) in items.windows(3).enumerate() {
            let [dot, name, arguments] = window else {
                continue;
            };
            let method = name.to_string();
            if dot.kind() != SyntaxKind::DOT
                || !methods.contains(&method.as_str())
                || !takes_no_argument(arguments)
            {
                continue;
            }
            let Some(first) = receiver_in_tokens(&items, at) else {
                continue;
            };
            let start = usize::from(items[first].text_range().start());
            let receiver = &source[start..usize::from(dot.text_range().start())];
            // `(&p).is_dir()` passes `&p`, as outside a macro.
            let receiver = receiver
                .strip_prefix('(')
                .and_then(|inner| inner.strip_suffix(')'))
                .filter(|inner| inner.starts_with('&') && first + 1 == at)
                .map_or_else(|| format!("&{}", receiver.trim_end()), str::to_owned);
            edits.push((
                start..usize::from(arguments.text_range().end()),
                format!("{to}{method}({receiver})"),
            ));
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    let mut from = source.len();
    for (range, text) in edits {
        // A call held by one already cut is part of its text.
        if range.end <= from {
            from = range.start;
            edited.replace_range(range, &text);
        }
    }
    Ok(edited)
}

/// Whether `arguments`, a macro's token group, is an empty pair of
/// parentheses.
fn takes_no_argument(arguments: &ra_ap_syntax::SyntaxElement) -> bool {
    use ra_ap_syntax::SyntaxKind;
    arguments.as_node().is_some_and(|group| {
        group
            .children_with_tokens()
            .map(|token| token.kind())
            .eq([SyntaxKind::L_PAREN, SyntaxKind::R_PAREN])
    })
}

/// Where the receiver of the method whose dot is `items[dot]` starts, among a
/// macro's tokens; `None` when it is not a chain this reads.
fn receiver_in_tokens(items: &[ra_ap_syntax::SyntaxElement], dot: usize) -> Option<usize> {
    use ra_ap_syntax::SyntaxKind;
    let names = |at: usize| {
        matches!(
            items[at].kind(),
            SyntaxKind::IDENT | SyntaxKind::SELF_KW | SyntaxKind::CRATE_KW | SyntaxKind::SUPER_KW
        )
    };
    let mut at = dot;
    loop {
        // One operand, read back over its call, index and `?` suffixes.
        at = at.checked_sub(1)?;
        while items[at].kind() == SyntaxKind::QUESTION {
            at = at.checked_sub(1)?;
        }
        while items[at].kind() == SyntaxKind::TOKEN_TREE {
            let called = at
                .checked_sub(1)
                .filter(|before| names(*before) || items[*before].kind() == SyntaxKind::TOKEN_TREE);
            match called {
                Some(before) => at = before,
                // A parenthesised group starts the chain itself.
                None => return items[at].to_string().starts_with('(').then_some(at),
            }
        }
        if !names(at) {
            return None;
        }
        match at
            .checked_sub(1)
            .map(|before| (before, items[before].kind()))
        {
            Some((before, SyntaxKind::DOT | SyntaxKind::COLON2)) => at = before,
            // `a::b` as the lexer splits it inside a macro.
            Some((before, SyntaxKind::COLON))
                if before > 0 && items[before - 1].kind() == SyntaxKind::COLON =>
            {
                at = before - 1;
            }
            _ => return Some(at),
        }
    }
}

/// Give the free function `function` a new leading parameter `param` and pass
/// `arg` first at every call of it in `source` (#1276): a value threaded down a
/// call chain, as a verb's `&mut Input` is, one function per step, bottom-up.
///
/// `function` is a bare name or a path (`record::decide_record`). The
/// definition named by its last segment gets `param` after its `(`; each call
/// whose callee path ends in `function`'s segments, with nothing before them
/// but `crate`, `self` or `super`, gets `arg` after its `(`, a `, ` following
/// either where the list already held something. Another module's function of
/// the same name (`step::run_config` for a bare `run_config`) and a method
/// call of the same name are left alone. Inside a macro's token tree
/// (`assert!(f(x))`) only a bare call is threaded: a qualified one is left.
///
/// A call in test code (inside a `#[test]` function or a `#[cfg(test)]`
/// module) passes `test_arg` instead: a test has no caller's value in scope,
/// so it hands the function a fixture of its own.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn add_leading_argument(
    source: &str,
    edition: Edition,
    function: &str,
    (param, arg, test_arg): (&str, &str, &str),
) -> Result<String, CouldNotLook> {
    add_leading_argument_beside(source, edition, function, (param, arg, test_arg), &[])
}

/// [`add_leading_argument`], where a call whose first argument is spelled as
/// one of `also` already passes it: the spellings a later step of the same
/// recipe respells the argument into (`files` -> `cache.files()`), so a second
/// run of the recipe rewrites nothing.
///
/// # Errors
///
/// As [`add_leading_argument`].
pub fn add_leading_argument_beside(
    source: &str,
    edition: Edition,
    function: &str,
    (param, arg, test_arg): (&str, &str, &str),
    also: &[&str],
) -> Result<String, CouldNotLook> {
    add_leading_argument_among(source, edition, function, (param, arg, test_arg), also, &[])
}

/// [`add_leading_argument_beside`], where `among` names every function the
/// same step threads: a call in test code inside one of them forwards the
/// parameter that function is given in the same pass, as it does inside a
/// function that takes it already ([`held_param`]).
///
/// # Errors
///
/// As [`add_leading_argument`].
pub fn add_leading_argument_among(
    source: &str,
    edition: Edition,
    function: &str,
    (param, arg, test_arg): (&str, &str, &str),
    also: &[&str],
    among: &[&str],
) -> Result<String, CouldNotLook> {
    add_leading_arguments_among(
        source,
        edition,
        &[function],
        (param, arg, test_arg),
        also,
        among,
    )
}

/// [`add_leading_argument_among`] for every one of `functions`, over ONE
/// parse of `source` (CLOUD-2904): a step naming hundreds of functions parsed
/// a large file once per name, 37 minutes a pass over this repository. Each
/// name's edits are decided on the original tree — a call's spelling reads
/// `among`, never another name's edit — so one parse decides as the per-name
/// passes did. A name the source never spells is not looked for.
///
/// # Errors
///
/// As [`add_leading_argument`].
pub fn add_leading_arguments_among(
    source: &str,
    edition: Edition,
    functions: &[&str],
    (param, arg, test_arg): (&str, &str, &str),
    also: &[&str],
    among: &[&str],
) -> Result<String, CouldNotLook> {
    let spelled_here: Vec<&str> = functions
        .iter()
        .copied()
        .filter(|function| source.contains(function.rsplit("::").next().unwrap_or(function).trim()))
        .collect();
    if spelled_here.is_empty() {
        return Ok(source.to_owned());
    }
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut inserts: Vec<(usize, String)> = spelled_here
        .iter()
        .filter_map(|function| {
            leading_inserts(&root, function, (param, arg, test_arg), also, among)
        })
        .flatten()
        .collect();
    // Spliced from the end, so each offset still holds when it is used.
    inserts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    inserts.dedup();
    let mut edited = source.to_owned();
    for (at, text) in inserts {
        edited.insert_str(at, &text);
    }
    Ok(edited)
}

/// The insertions threading `param` through `function` in `root`, each the
/// offset just past a `(` and the text to put there; `None` where its
/// definition here already takes the parameter, so its calls are left too.
fn leading_inserts(
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
    (param, arg, test_arg): (&str, &str, &str),
    also: &[&str],
    among: &[&str],
) -> Option<Vec<(usize, String)>> {
    let mut inserts: Vec<(usize, String)> = Vec::new();
    let defined = function.rsplit("::").next().unwrap_or(function);
    // A QUALIFIED NAME (`step::run_config`) names another module's function:
    // only its calls here are threaded, never a same-named definition here
    // (`lib.rs`'s own `run_config`).
    let defines_here = !function.contains("::");
    for definition in root
        .descendants()
        .filter_map(ast::Fn::cast)
        .filter(|_| defines_here)
    {
        let named = ast::HasName::name(&definition).is_some_and(|name| name.text() == defined);
        // A same-named function of a nested module is another item (CLOUD-2904).
        // So is an associated function of an `impl` or a `trait`
        // (`Record::issue`): its calls go through its type, never a bare name.
        let associated = definition
            .syntax()
            .parent()
            .is_some_and(|parent| ast::AssocItemList::can_cast(parent.kind()));
        if !named || associated || in_a_module_defining(definition.syntax(), defined) {
            continue;
        }
        if let Some(params) = definition.param_list() {
            // A METHOD OF THE SAME NAME IS ANOTHER FUNCTION: its calls are
            // method calls, never threaded, and a leading parameter before
            // `self` does not parse.
            if params.self_param().is_some() {
                continue;
            }
            // IDEMPOTENT (17 Dec): a definition that already takes `param`
            // first is left as it is, so a second run rewrites nothing.
            // Taken first, or bound anywhere in the list: a later step may
            // have folded it into a pair (`(root, overrides): (..)`).
            let name = param.split(':').next().unwrap_or(param).trim();
            let binds = params.params().any(|one| {
                one.pat().is_some_and(|pat| {
                    pat.syntax()
                        .descendants()
                        .filter_map(ast::IdentPat::cast)
                        .any(|bound| bound.name().is_some_and(|got| got.text() == name))
                })
            });
            if binds
                || params
                    .params()
                    .next()
                    .is_some_and(|first| spelled(&first.syntax().to_string()) == spelled(param))
            {
                // ITS CALLS ARE THREADED TOO: a later step may have respelled
                // the argument (`here-to-param` turns it into the caller's
                // `root`), so the call's own spelling cannot say so.
                return None;
            }
            let empty = params.params().next().is_none() && params.self_param().is_none();
            if let Some(insert) = after_open(params.syntax(), param, empty) {
                inserts.push(insert);
            }
        }
    }
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        if !callee
            .path()
            .is_some_and(|path| names_function(&path, function))
            || shadowed(call.syntax(), function)
        {
            continue;
        }
        if let Some(args) = call.arg_list() {
            let empty = args.args().next().is_none();
            let (passed, other) = spellings(call.syntax(), param, (arg, test_arg), among);
            let (passed, other) = (passed.as_str(), other.as_str());
            // IDEMPOTENT: a call that already passes it first is left too,
            // spelled as the argument or as the parameter's own name (a later
            // `here-to-param` respells the one into the other) — or as the
            // OTHER spelling: a production call deliberately pointed at the test
            // argument (the real filesystem where the run's is not carried yet)
            // already has it, and a second run must not add the run's beside it.
            // ANY POSITION (20 Dec): a later recipe may add another argument in
            // front (`&Disk` before the run's cache), and the second run must
            // still see the one this step added.
            if args.args().any(|first| {
                leads_with(&first, passed, param)
                    || leads_with(&first, other, param)
                    || also.iter().any(|one| leads_with(&first, one, param))
            }) {
                continue;
            }
            if let Some(insert) = after_open(args.syntax(), passed, empty) {
                inserts.push(insert);
            }
        }
    }
    inserts.extend(macro_calls(
        root,
        function,
        param,
        (arg, test_arg),
        (also, among),
    ));
    Some(inserts)
}

/// Replace the initializer of each `let <name> = <expr>;` whose expression is
/// spelled `from`, whitespace aside, with `to` (schema 1.21): a block
/// extracted into a helper, every copy of it respelled as the call. Only a
/// `let` binding exactly `name` is matched, inside a function named in
/// `within` (every function when empty); the same expression anywhere else —
/// an argument, a return, a string, another binding's initializer — is kept.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn replace_let_initializer(
    source: &str,
    edition: Edition,
    (name, from, to): (&str, &str, &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let wanted = spelled(from);
    let mut edits: Vec<std::ops::Range<usize>> = Vec::new();
    for binding in root.descendants().filter_map(ast::LetStmt::cast) {
        let named = binding.pat().is_some_and(|pat| match pat {
            ast::Pat::IdentPat(ident) => ident.name().is_some_and(|got| got.text() == name),
            _ => false,
        });
        let Some(initializer) = binding.initializer() else {
            continue;
        };
        let inside = within.is_empty()
            || binding
                .syntax()
                .ancestors()
                .find_map(ast::Fn::cast)
                .and_then(|function| ast::HasName::name(&function))
                .is_some_and(|function| within.contains(&function.text().to_string().as_str()));
        if named && inside && spelled(&initializer.syntax().to_string()) == wanted {
            let range = initializer.syntax().text_range();
            edits.push(usize::from(range.start())..usize::from(range.end()));
        }
    }
    edits.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in edits {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Respell every expression written `from`, whitespace aside, as `to` (schema
/// 1.24): a value's private field read from outside its module, each read
/// respelled as the method that now answers it. A whole expression is matched,
/// so a longer path or a longer chain's tail is kept while a chain that starts
/// with it changes at its head; a string and a comment are no expression and
/// are kept. A macro's arguments are matched by the same tokens
/// ([`expressions_in_macros`]). Only inside a function named in `within`,
/// every function when empty.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn respell_expression(
    source: &str,
    edition: Edition,
    (from, to): (&str, &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let wanted = spelled(from);
    let inside = |node: &ra_ap_syntax::SyntaxNode| {
        within.is_empty()
            || node
                .ancestors()
                .find_map(ast::Fn::cast)
                .and_then(|function| ast::HasName::name(&function))
                .is_some_and(|function| within.contains(&function.text().to_string().as_str()))
    };
    let root = parse.syntax_node();
    let mut edits: Vec<std::ops::Range<usize>> = root
        .descendants()
        .filter_map(ast::Expr::cast)
        .filter(|found| spelled(&found.syntax().to_string()) == wanted)
        .filter(|found| inside(found.syntax()))
        .map(|found| {
            let range = found.syntax().text_range();
            usize::from(range.start())..usize::from(range.end())
        })
        .collect();
    for call in root.descendants().filter_map(ast::MacroCall::cast) {
        if let Some(arguments) = call.token_tree()
            && inside(call.syntax())
        {
            edits.extend(expressions_in_macros(&arguments, &wanted));
        }
    }
    edits.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in edits {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Where a macro's `arguments` spell the expression `wanted`: a run of whole
/// tokens, with only whitespace between them, that neither continues a path or
/// a chain before it nor, ending in a name, is that path's or method's own
/// longer spelling after it.
fn expressions_in_macros(arguments: &ast::TokenTree, wanted: &str) -> Vec<std::ops::Range<usize>> {
    use ra_ap_syntax::SyntaxKind;
    let tokens: Vec<ra_ap_syntax::SyntaxElement> = arguments
        .syntax()
        .descendants_with_tokens()
        .filter(|item| item.as_token().is_some() && item.kind() != SyntaxKind::WHITESPACE)
        .collect();
    let ends_in_a_name = wanted.ends_with(|last: char| last.is_alphanumeric() || last == '_');
    (0..tokens.len())
        .filter(|start| bare_in_tokens(&tokens, *start))
        .filter_map(|start| {
            let mut run = String::new();
            let mut last = None;
            let mut rest = tokens.iter().skip(start);
            while run.len() < wanted.len() {
                let token = rest.next()?;
                run.push_str(token.as_token()?.text());
                last = Some(token);
            }
            let longer = ends_in_a_name
                && rest.next().is_some_and(|after| {
                    matches!(
                        after.kind(),
                        SyntaxKind::L_PAREN
                            | SyntaxKind::COLON
                            | SyntaxKind::COLON2
                            | SyntaxKind::BANG
                    )
                });
            let range = tokens.get(start)?.text_range().cover(last?.text_range());
            (run == wanted && !longer).then(|| usize::from(range.start())..usize::from(range.end()))
        })
        .collect()
}

/// Route each field access `<receiver>.<field>`, for a field in `fields`,
/// through `via` (schema 1.22): `self.parses` becomes `self.state.parses`,
/// so a struct's fields can move into one held value without a hand edit per
/// read. Only a field expression is matched, inside a function named in
/// `within` (every function when empty); a method call of the same name
/// (`self.parses()`), a struct literal's or a declaration's field, a longer
/// name, a string and a comment are kept, and an access already through `via`
/// is left, so a second run rewrites nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn route_field_access(
    source: &str,
    edition: Edition,
    (fields, via): (&[&str], &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut inserts: Vec<usize> = Vec::new();
    for access in root.descendants().filter_map(ast::FieldExpr::cast) {
        let Some(name) = access.name_ref() else {
            continue;
        };
        if !fields.contains(&name.text().to_string().as_str()) {
            continue;
        }
        let routed = match access.expr() {
            Some(ast::Expr::FieldExpr(receiver)) => receiver
                .name_ref()
                .is_some_and(|through| through.text() == via),
            _ => false,
        };
        let inside = within.is_empty()
            || access
                .syntax()
                .ancestors()
                .find_map(ast::Fn::cast)
                .and_then(|function| ast::HasName::name(&function))
                .is_some_and(|function| within.contains(&function.text().to_string().as_str()));
        if !routed && inside {
            inserts.push(usize::from(name.syntax().text_range().start()));
        }
    }
    inserts.sort_unstable_by_key(|at| std::cmp::Reverse(*at));
    let mut edited = source.to_owned();
    for at in inserts {
        edited.insert_str(at, &format!("{via}."));
    }
    Ok(edited)
}

/// Drop the `const` qualifier from every function named in `functions`
/// (schema 1.22): a function whose body now reads through a smart pointer, which
/// a `const fn` cannot dereference. Only the qualifier of a definition of that
/// name is removed, with the space after it; a `const` item, a `const` block,
/// a function of another name and a string are kept, and a function already
/// without it is left, so a second run rewrites nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn drop_const_fn(
    source: &str,
    edition: Edition,
    functions: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut cuts: Vec<std::ops::Range<usize>> = root
        .descendants()
        .filter_map(ast::Fn::cast)
        .filter(|function| {
            ast::HasName::name(function)
                .is_some_and(|name| functions.contains(&name.text().to_string().as_str()))
        })
        .filter_map(|function| function.const_token())
        .map(|token| {
            let range = token.text_range();
            let after = token
                .next_token()
                .filter(|next| next.kind().is_trivia())
                .map_or(range.end(), |space| space.text_range().end());
            usize::from(range.start())..usize::from(after)
        })
        .collect();
    cuts.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in cuts {
        edited.replace_range(range, "");
    }
    Ok(edited)
}

/// Give the method `method` a new parameter `param` right after its `self`,
/// and pass `arg` first at every call of it in `source` (schema 1.20): a run's
/// value threaded into a method, as [`add_leading_argument`] threads it into a
/// free function. Only a definition inside an `impl` or a `trait` taking
/// `self` is changed; every method call of that name (`recv.m(..)`, also
/// inside a macro's token tree, `assert!(x.m())`) gets the argument. A free
/// function of the same name and a path call `T::m(x)` are left alone.
///
/// A call in test code passes `test_arg` instead. A definition already
/// binding `param`'s name, and a call whose arguments already lead with either
/// spelling or the parameter's own name, are left, so a second run rewrites
/// nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn add_method_argument(
    source: &str,
    edition: Edition,
    method: &str,
    (param, arg, test_arg): (&str, &str, &str),
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let named = param.split(':').next().unwrap_or(param).trim();
    let mut inserts: Vec<(usize, String)> = method_definitions(&root, method, param);
    let threaded = |inside: &str, passed: &str, other: &str| {
        let inside = spelled(inside);
        [
            spelled(passed),
            spelled(other),
            named.to_owned(),
            format!("&{named}"),
        ]
        .iter()
        .any(|wanted| inside == *wanted || inside.starts_with(&format!("{wanted},")))
    };
    for call in root.descendants().filter_map(ast::MethodCallExpr::cast) {
        if call.name_ref().is_none_or(|name| name.text() != method) {
            continue;
        }
        let Some(args) = call.arg_list() else {
            continue;
        };
        let (passed, other) = if in_test_code(call.syntax()) {
            (test_arg, arg)
        } else {
            (arg, test_arg)
        };
        let listed: Vec<String> = args.args().map(|one| one.syntax().to_string()).collect();
        if threaded(&listed.join(","), passed, other) {
            continue;
        }
        let Some(open) = args.syntax().first_token() else {
            continue;
        };
        let text = if listed.is_empty() {
            passed.to_owned()
        } else {
            format!("{passed}, ")
        };
        inserts.push((usize::from(open.text_range().end()), text));
    }
    for (open, inside, in_test) in macro_method_calls(&root, method) {
        let (passed, other) = if in_test {
            (test_arg, arg)
        } else {
            (arg, test_arg)
        };
        if threaded(&inside, passed, other) {
            continue;
        }
        let text = if spelled(&inside).is_empty() {
            passed.to_owned()
        } else {
            format!("{passed}, ")
        };
        inserts.push((open, text));
    }
    inserts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    inserts.dedup();
    let mut edited = source.to_owned();
    for (at, text) in inserts {
        edited.insert_str(at, &text);
    }
    Ok(edited)
}

/// The inserts giving each `method` of an `impl` or a `trait` that takes
/// `self` the parameter `param` after its receiver, unless it binds the
/// parameter's name already.
fn method_definitions(
    root: &ra_ap_syntax::SyntaxNode,
    method: &str,
    param: &str,
) -> Vec<(usize, String)> {
    let named = param.split(':').next().unwrap_or(param).trim();
    let mut inserts = Vec::new();
    for definition in root.descendants().filter_map(ast::Fn::cast) {
        let associated = definition
            .syntax()
            .parent()
            .is_some_and(|parent| ast::AssocItemList::can_cast(parent.kind()));
        let is_named = ast::HasName::name(&definition).is_some_and(|name| name.text() == method);
        let Some(params) = definition.param_list() else {
            continue;
        };
        let Some(receiver) = params.self_param() else {
            continue;
        };
        if !associated || !is_named {
            continue;
        }
        let binds = params.params().any(|one| {
            one.pat().is_some_and(|pat| {
                pat.syntax()
                    .descendants()
                    .filter_map(ast::IdentPat::cast)
                    .any(|bound| bound.name().is_some_and(|got| got.text() == named))
            })
        });
        if !binds {
            inserts.push((
                usize::from(receiver.syntax().text_range().end()),
                format!(", {param}"),
            ));
        }
    }
    inserts
}

/// Each method call `.method(..)` inside a macro's token tree
/// (`assert_eq!(x.m(), y)`), which the parser leaves as tokens: a `.`, the
/// method's name, then a parenthesised tree. Each is (offset just past the
/// `(`, the text between the parentheses, whether it sits in test code).
fn macro_method_calls(root: &ra_ap_syntax::SyntaxNode, method: &str) -> Vec<(usize, String, bool)> {
    use ra_ap_syntax::SyntaxKind;
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    let mut found = Vec::new();
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for window in items.windows(3) {
            let [dot, name, args] = window else {
                continue;
            };
            let is_method = dot.kind() == SyntaxKind::DOT
                && name.as_token().is_some_and(|token| {
                    token.kind() == SyntaxKind::IDENT && token.text() == method
                });
            let Some(args) = args.as_node() else {
                continue;
            };
            let Some(open) = args.first_token() else {
                continue;
            };
            if !is_method || open.kind() != SyntaxKind::L_PAREN {
                continue;
            }
            let text = args.text().to_string();
            let inside = text
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(')'))
                .unwrap_or(&text)
                .to_owned();
            found.push((
                usize::from(open.text_range().end()),
                inside,
                in_test_code(args),
            ));
        }
    }
    found
}

/// Whether the name starting at `items[start]` inside a macro's tokens stands
/// bare: not a method (`.f`), not a later segment of a path (`a::f`), not a
/// definition (`fn f`). A LONE `:` SEPARATES (`json!({"k": f(x)})`) and leaves
/// the name bare: a path's `::` arrives as two `:` tokens, so only a `:` after
/// another `:` qualifies it.
fn bare_in_tokens(items: &[ra_ap_syntax::SyntaxElement], start: usize) -> bool {
    use ra_ap_syntax::SyntaxKind;
    let Some(before_at) = start.checked_sub(1) else {
        return true;
    };
    let Some(before) = items.get(before_at) else {
        return true;
    };
    match before.kind() {
        SyntaxKind::DOT | SyntaxKind::COLON2 | SyntaxKind::FN_KW => false,
        SyntaxKind::COLON => before_at
            .checked_sub(1)
            .and_then(|earlier| items.get(earlier))
            .is_none_or(|earlier| earlier.kind() != SyntaxKind::COLON),
        _ => true,
    }
}

/// The inserts for bare calls `function(..)` inside a macro's token tree
/// (`assert!(f(x))`), which the parser leaves as tokens: an identifier
/// followed by a parenthesised tree, whose previous token is not `.`, `::` or
/// `fn` (a method, another path's segment, or a definition).
fn macro_calls(
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
    param: &str,
    (arg, test_arg): (&str, &str),
    (also, among): (&[&str], &[&str]),
) -> Vec<(usize, String)> {
    use ra_ap_syntax::SyntaxKind;
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    let mut inserts = Vec::new();
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for at in 0..items.len() {
            // A QUALIFIED NAME MATCHES ITS WHOLE PATH (`batten::land::verify`):
            // its segments and their `::` read back from the last identifier.
            let Some(start) = path_start(&items, at, function) else {
                continue;
            };
            let bare = bare_in_tokens(&items, start);
            let Some(args) = items.get(at + 1).and_then(|next| next.as_node()) else {
                continue;
            };
            let Some(open) = args.first_token() else {
                continue;
            };
            if !bare || open.kind() != SyntaxKind::L_PAREN || shadowed(&tree, function) {
                continue;
            }
            let empty = args
                .children_with_tokens()
                .filter(|inner| !trivia(inner.kind()))
                .count()
                == 2;
            let (passed, other) = spellings(args, param, (arg, test_arg), among);
            let (passed, other) = (passed.as_str(), other.as_str());
            // IDEMPOTENT, as a parsed call is ([`leads_with`]): a first argument
            // spelled as either argument, the parameter's own name, or a borrow
            // of a binding of that name, alone or leading a tuple, is skipped.
            let inside = spelled(&args.text().to_string());
            let inside = inside
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(')'))
                .unwrap_or(&inside);
            let named = param.split(':').next().unwrap_or(param).trim();
            let threaded = [
                spelled(passed),
                spelled(other),
                named.to_owned(),
                format!("&{named}"),
            ]
            .into_iter()
            .chain(also.iter().map(|one| spelled(one)))
            .collect::<Vec<_>>();
            let threaded = threaded.iter().any(|wanted| {
                inside == wanted
                    || inside.starts_with(&format!("{wanted},"))
                    || inside.starts_with(&format!("({wanted},"))
            });
            if threaded {
                continue;
            }
            let text = if empty {
                passed.to_owned()
            } else {
                format!("{passed}, ")
            };
            inserts.push((usize::from(open.text_range().end()), text));
        }
    }
    inserts
}

/// Whether the callee `path` names `function` (`a::b` or a bare `b`): its
/// segments end with the function's, and whatever precedes them is only
/// `crate`, `self` or `super`. So a bare `run_config` is not
/// `step::run_config`, another module's function of the same name.
fn names_function(path: &ast::Path, function: &str) -> bool {
    let got: Vec<String> = path
        .syntax()
        .text()
        .to_string()
        .split("::")
        .map(|segment| segment.trim().to_owned())
        .collect();
    let want: Vec<&str> = function.split("::").collect();
    if got.len() < want.len() {
        return false;
    }
    let (prefix, tail) = got.split_at(got.len() - want.len());
    tail.iter().zip(&want).all(|(got, want)| got == want)
        && prefix
            .iter()
            .all(|segment| matches!(segment.as_str(), "crate" | "self" | "super"))
}

/// `text` with its whitespace dropped: two spellings of one parameter or
/// argument compare equal however they are spaced.
fn spelled(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The insert putting `text` first inside the delimited `list`: the offset just
/// past its opening token, and `text` followed by `, ` unless the list is
/// `empty`.
fn after_open(list: &ra_ap_syntax::SyntaxNode, text: &str, empty: bool) -> Option<(usize, String)> {
    list.first_token().map(|open| {
        let at = usize::from(open.text_range().end());
        let text = if empty {
            text.to_owned()
        } else {
            format!("{text}, ")
        };
        (at, text)
    })
}

/// The name a call at `node` passes when its enclosing function takes `param`
/// (spelled alike) or is one of `among`, the functions the same step gives it:
/// a test helper handed the value, which its calls forward exactly as a
/// production caller holding it would. `None` otherwise, so a test case passes
/// `test_arg`.
fn held_param(node: &ra_ap_syntax::SyntaxNode, param: &str, among: &[&str]) -> Option<String> {
    let enclosing = node.ancestors().find_map(ast::Fn::cast)?;
    let wanted = spelled(param);
    let takes = enclosing.param_list().is_some_and(|params| {
        params
            .params()
            .any(|held| spelled(&held.syntax().to_string()) == wanted)
    });
    let given = ast::HasName::name(&enclosing).is_some_and(|name| {
        among.iter().any(|one| {
            one.rsplit("::")
                .next()
                .is_some_and(|last| name.text() == last)
        })
    });
    (takes || given).then(|| param.split(':').next().unwrap_or(param).trim().to_owned())
}

/// What a call at `node` passes, and the other spelling a call already
/// carrying either is left alone for: in test code the enclosing function's
/// own parameter where it takes one ([`held_param`]), else `test_arg`; in
/// production `arg`.
fn spellings(
    node: &ra_ap_syntax::SyntaxNode,
    param: &str,
    (arg, test_arg): (&str, &str),
    among: &[&str],
) -> (String, String) {
    if !in_test_code(node) {
        return (arg.to_owned(), test_arg.to_owned());
    }
    match held_param(node, param, among) {
        Some(name) => (name, test_arg.to_owned()),
        None => (test_arg.to_owned(), arg.to_owned()),
    }
}

/// Whether `node` sits in test code: under a function carrying `#[test]`, or a
/// module carrying `#[cfg(test)]`, read off each attribute's own path and
/// token tree.
fn in_test_code(node: &ra_ap_syntax::SyntaxNode) -> bool {
    node.ancestors().any(|ancestor| {
        let attrs: Vec<ast::Attr> = if let Some(function) = ast::Fn::cast(ancestor.clone()) {
            ast::HasAttrs::attrs(&function).collect()
        } else if let Some(module) = ast::Module::cast(ancestor) {
            ast::HasAttrs::attrs(&module).collect()
        } else {
            return false;
        };
        attrs.iter().any(|attr| {
            let Some(meta) = attr.meta() else {
                return false;
            };
            let spelled: String = meta
                .syntax()
                .text()
                .to_string()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            matches!(spelled.as_str(), "test" | "cfg(test)")
        })
    })
}

/// [`redirect_calls`] everywhere in `source`.
///
/// # Errors
///
/// The source does not parse.
pub fn redirect_calls(
    source: &str,
    edition: Edition,
    from: &[&str],
    to: &str,
) -> Result<String, CouldNotLook> {
    redirect_calls_within(source, edition, (from, to), &[])
}

/// Each statement that only calls one of `functions` — `f(ARGS);`, or the
/// discarded `let _ = f(ARGS);` — removed with its line (schema 1.16): a case's
/// clean-up of a disk it no longer touches (AU31, `std::fs::remove_dir_all` of
/// a store a case now holds in memory). A non-empty `within` removes only the
/// statements inside a function of one of those names. A call used as a value,
/// a bound `let x = f(..)`, a method of the name and a call inside a macro's
/// tokens are left, so a re-run removes nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn drop_call_statements(
    source: &str,
    edition: Edition,
    functions: &[&str],
    within: &[&str],
) -> Result<String, CouldNotLook> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let named = |expr: Option<ast::Expr>| match expr {
        Some(ast::Expr::CallExpr(call)) => match call.expr() {
            Some(ast::Expr::PathExpr(callee)) => {
                functions.contains(&squeezed(&callee.syntax().text().to_string()).as_str())
            }
            _ => false,
        },
        _ => false,
    };
    let inside = |node: &ra_ap_syntax::SyntaxNode| {
        within.is_empty()
            || node.ancestors().filter_map(ast::Fn::cast).any(|item| {
                item.name()
                    .is_some_and(|name| within.iter().any(|named| name.text() == *named))
            })
    };
    let root = parse.syntax_node();
    let mut spans: Vec<std::ops::Range<usize>> = root
        .descendants()
        .filter_map(ast::ExprStmt::cast)
        .filter(|statement| named(statement.expr()) && inside(statement.syntax()))
        .map(|statement| statement.syntax().text_range())
        .chain(
            root.descendants()
                .filter_map(ast::LetStmt::cast)
                .filter(|binding| {
                    matches!(binding.pat(), Some(ast::Pat::WildcardPat(_)))
                        && named(binding.initializer())
                        && inside(binding.syntax())
                })
                .map(|binding| binding.syntax().text_range()),
        )
        .map(|range| lines_alone(source, usize::from(range.start())..usize::from(range.end())))
        .collect();
    spans.sort_by_key(|span| std::cmp::Reverse(span.start));
    spans.dedup();
    let mut out = source.to_owned();
    for span in spans {
        out.replace_range(span, "");
    }
    Ok(out)
}

/// `span` widened to its whole lines, indentation and newline included, where
/// it stands alone on them, so removing it leaves no blank line behind.
fn lines_alone(source: &str, span: std::ops::Range<usize>) -> std::ops::Range<usize> {
    let line_start = source[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let line_end = source[span.end..]
        .find('\n')
        .map_or(source.len(), |at| span.end + at + 1);
    let alone = source[line_start..span.start].trim().is_empty()
        && source[span.end..line_end].trim().is_empty();
    if alone { line_start..line_end } else { span }
}

/// Whether `body` holds one `return` of nothing and no more, its semicolon or
/// none.
fn only_returns(body: &ast::BlockExpr) -> bool {
    let mut held = body
        .stmt_list()
        .into_iter()
        .flat_map(|list| list.syntax().children());
    let (Some(only), None) = (held.next(), held.next()) else {
        return false;
    };
    let returned = match ast::ExprStmt::cast(only.clone()) {
        Some(statement) => statement.expr(),
        None => ast::Expr::cast(only),
    };
    matches!(returned, Some(ast::Expr::ReturnExpr(empty)) if empty.expr().is_none())
}

/// Each statement `if !cfg!(CFG) { return; }` removed with its lines and the
/// comment lines directly above it (schema 1.27): a case's skip off one
/// platform, once what tied it there is gone. One with an `else`, a returned
/// value or another statement, another `cfg`, and one inside a macro's tokens
/// are left, so a re-run removes nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when `source` does not parse.
pub fn drop_cfg_returns(source: &str, edition: Edition, cfg: &str) -> Result<String, CouldNotLook> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let text = |node: Option<ra_ap_syntax::SyntaxNode>| {
        node.map_or_default(|node| squeezed(&node.text().to_string()))
    };
    let guard = squeezed(&format!("!cfg!({cfg})"));
    let mut spans: Vec<std::ops::Range<usize>> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::IfExpr::cast)
        .filter(|skip| {
            skip.else_branch().is_none()
                && text(skip.condition().map(|test| test.syntax().clone())) == guard
                && skip.then_branch().is_some_and(|body| only_returns(&body))
        })
        .map(|skip| {
            let range = skip.syntax().text_range();
            let mut span =
                lines_alone(source, usize::from(range.start())..usize::from(range.end()));
            while source[..span.start].ends_with('\n') {
                let above = source[..span.start - 1].rfind('\n').map_or(0, |at| at + 1);
                if !source[above..span.start].trim_start().starts_with("//") {
                    break;
                }
                span.start = above;
            }
            span
        })
        .collect();
    spans.sort_by_key(|span| std::cmp::Reverse(span.start));
    let mut out = source.to_owned();
    for span in spans {
        out.replace_range(span, "");
    }
    Ok(out)
}

/// Each expression statement `f(ARGS);` whose callee is one of `functions`
/// becomes `let <bind> = f(ARGS);`, and each discarded `let _ = f(ARGS);`
/// becomes `let <bind> = f(ARGS);` (schema 1.13): a call whose effect a case
/// relied on now hands back the value the case holds instead (AU27, a stand-in
/// installed for the process becomes the run's forge value). A call already
/// bound, one used as a value, a method of the name and a call inside a macro's
/// tokens are left, so a re-run binds nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn bind_calls(
    source: &str,
    edition: Edition,
    functions: &[&str],
    bind: &str,
) -> Result<String, CouldNotLook> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let named = |expr: Option<ast::Expr>| match expr {
        Some(ast::Expr::CallExpr(call)) => match call.expr() {
            Some(ast::Expr::PathExpr(callee)) => {
                functions.contains(&squeezed(&callee.syntax().text().to_string()).as_str())
            }
            _ => false,
        },
        _ => false,
    };
    // Each edit is (start, end, text): a bare statement gains `let <bind> = `
    // at its start; a discarded `let _ = f(..);` has its `_` replaced, so a
    // value the case dropped is now the one it holds (18 Dec, the lease cases
    // re-stand a remote with `let _ = standing(..)`).
    let root = parse.syntax_node();
    let mut edits: Vec<(usize, usize, String)> = root
        .descendants()
        .filter_map(ast::ExprStmt::cast)
        .filter(|statement| named(statement.expr()))
        .map(|statement| {
            let start = usize::from(statement.syntax().text_range().start());
            (start, start, format!("let {bind} = "))
        })
        .chain(
            root.descendants()
                .filter_map(ast::LetStmt::cast)
                .filter(|binding| named(binding.initializer()))
                .filter_map(|binding| match binding.pat()? {
                    ast::Pat::WildcardPat(wild) => {
                        let range = wild.syntax().text_range();
                        Some((
                            usize::from(range.start()),
                            usize::from(range.end()),
                            bind.to_owned(),
                        ))
                    }
                    _ => None,
                }),
        )
        .collect();
    edits.sort_unstable_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut out = source.to_owned();
    for (start, end, text) in edits {
        out.replace_range(start..end, &text);
    }
    Ok(out)
}

/// Each function named in `within` gains `statement` as the first line of its
/// body, at its first statement's indentation, with `$FN` respelled as the
/// function's own name (schema 1.14): a value each case binds for itself,
/// named after it so no two cases share it (AU26: every parse-cache case holds
/// its own `ParseCache`, filed under a directory named for the case). A body
/// already holding the statement, whitespace ignored, is left, so a re-run
/// inserts nothing; a function not named, a body-less declaration and a
/// method of the name in an `impl` are left too.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn bind_at_entry(
    source: &str,
    edition: Edition,
    within: &[&str],
    statement: &str,
) -> Result<String, CouldNotLook> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut inserts: Vec<(usize, String)> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::Fn::cast)
        .filter(|function| {
            !function
                .syntax()
                .ancestors()
                .skip(1)
                .any(|node| ast::Impl::can_cast(node.kind()))
        })
        .filter_map(|function| {
            let name = ast::HasName::name(&function)?.text().to_string();
            if !within.contains(&name.as_str()) {
                return None;
            }
            let line = statement.replace("$FN", &name);
            let list = function.body()?.stmt_list()?;
            if squeezed(&list.syntax().text().to_string()).contains(&squeezed(&line)) {
                return None;
            }
            // A BINDING ONLY WHERE IT IS READ AND NOT ALREADY HELD: a namesake
            // `fn` whose body never names the bound value, or whose parameters
            // already declare it, is not the function the step means, and a
            // binding there reads a value it does not hold.
            if let Some(bound) = bound_name(&line) {
                let names = |node: &ra_ap_syntax::SyntaxNode| {
                    node.descendants_with_tokens()
                        .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                        .any(|token| {
                            token.kind() == ra_ap_syntax::SyntaxKind::IDENT && token.text() == bound
                        })
                };
                // A body's own `let` of the name, plain or inside a pattern,
                // holds its own value: a binding above it is never read.
                let bound_by_body = list.statements().any(|statement| {
                    let ast::Stmt::LetStmt(local) = statement else {
                        return false;
                    };
                    local.pat().is_some_and(|pat| {
                        pat.syntax()
                            .descendants()
                            .filter_map(ast::IdentPat::cast)
                            .filter_map(|ident| ident.name())
                            .any(|name| name.text() == bound)
                    })
                });
                let held = bound_by_body
                    || function
                        .param_list()
                        .is_some_and(|params| names(params.syntax()));
                if held || !names(list.syntax()) {
                    return None;
                }
            }
            let open = list.l_curly_token()?;
            // The indentation of the body's first line, else four spaces past
            // the `fn`'s own.
            let after = &source[usize::from(open.text_range().end())..];
            let indent = after
                .split('\n')
                .nth(1)
                .map(|first| {
                    first
                        .chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .collect::<String>()
                })
                .filter(|indent| !indent.is_empty())
                .unwrap_or_else(|| {
                    let start = usize::from(function.syntax().text_range().start());
                    let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
                    format!("{}    ", &source[line_start..start])
                });
            // AFTER THE BODY'S LEADING ITEMS (`use …;`, a nested `fn`): an item
            // following a statement is `items_after_statements`, so the binding
            // goes below them.
            let at = list
                .statements()
                .take_while(|stmt| matches!(stmt, ast::Stmt::Item(_)))
                .last()
                .map_or(open.text_range().end(), |item| {
                    item.syntax().text_range().end()
                });
            Some((usize::from(at), format!("\n{indent}{line}")))
        })
        .collect();
    inserts.sort_unstable_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut out = source.to_owned();
    for (at, text) in inserts {
        out.insert_str(at, &text);
    }
    Ok(out)
}

/// The name a `let` statement binds, for a plain identifier pattern
/// (`let stores = …;`, `let mut x: T = …;`); `None` for any other statement.
fn bound_name(statement: &str) -> Option<&str> {
    let rest = statement.trim_start().strip_prefix("let ")?.trim_start();
    let rest = rest.strip_prefix("mut ").map_or(rest, str::trim_start);
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Remove every `const` item named in `names`, with its doc comments and
/// attributes (S1, 18 Dec: the read bounds no read uses any more). Only an
/// item's own name is matched: a use of the name, a string, a comment or a
/// longer name is kept, and every byte outside a removed item prints back
/// identical, its trailing newline included in the cut.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn remove_const_items(
    source: &str,
    edition: Edition,
    names: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut cuts: Vec<std::ops::Range<usize>> = root
        .descendants()
        .filter_map(ast::Const::cast)
        .filter(|item| {
            ast::HasName::name(item)
                .is_some_and(|name| names.iter().any(|wanted| name.text() == *wanted))
        })
        .map(|item| {
            // The node's range covers its doc comments and attributes; the
            // line's own newline goes with it.
            let range = item.syntax().text_range();
            let start = usize::from(range.start());
            let mut end = usize::from(range.end());
            if source[end..].starts_with('\n') {
                end += 1;
            }
            start..end
        })
        .collect();
    if cuts.is_empty() {
        return Ok(source.to_owned());
    }
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.start));
    let mut out = source.to_owned();
    for cut in cuts {
        out.replace_range(cut, "");
    }
    Ok(out)
}

/// Every struct literal of the type named `ty` (its path's last segment) that
/// has a field named `after` and none named `field` gains `field` on the line
/// after `after`'s, at the same indentation (18 Dec: a field added to a type
/// with many `const` literals). A literal already holding `field` is left
/// alone, so a second run rewrites nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the source does not parse.
pub fn add_struct_field(
    source: &str,
    edition: Edition,
    (ty, after): (&str, &str),
    (field, value): (&str, &str),
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let named = |item: &ast::RecordExprField, wanted: &str| {
        item.field_name().is_some_and(|name| name.text() == wanted)
    };
    let mut inserts: Vec<(usize, String)> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::RecordExpr::cast)
        .filter(|literal| {
            let Some(segment) = literal.path().and_then(|path| path.segment()) else {
                return false;
            };
            let spelled = segment.syntax().text();
            // `Self { .. }` names the type of the `impl` it sits in: a
            // hand-written `Clone` is a literal of the type as much as
            // `Bundle { .. }` is (AU26, 19 Dec: one was missed).
            spelled == ty
                || (spelled == "Self"
                    && literal
                        .syntax()
                        .ancestors()
                        .find_map(ast::Impl::cast)
                        .and_then(|item| item.self_ty())
                        .is_some_and(|self_ty| {
                            self_ty.syntax().text().to_string().rsplit("::").next() == Some(ty)
                        }))
        })
        .filter_map(|literal| {
            let fields: Vec<ast::RecordExprField> =
                literal.record_expr_field_list()?.fields().collect();
            if fields.iter().any(|item| named(item, field)) {
                return None;
            }
            let anchor = fields.iter().find(|item| named(item, after))?;
            let start = usize::from(anchor.syntax().text_range().start());
            let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
            let indent = &source[line_start..start];
            let end = usize::from(anchor.syntax().text_range().end());
            let line_end = source[end..].find('\n').map_or(source.len(), |at| end + at);
            // Only an anchor alone on its line: in a one-line literal the line
            // ends past the closing brace.
            let rest = source[end..line_end].trim();
            if !indent.trim().is_empty() || !(rest.is_empty() || rest == ",") {
                return None;
            }
            Some((line_end, format!("\n{indent}{field}: {value},")))
        })
        .collect();
    inserts.sort_by_key(|insert| std::cmp::Reverse(insert.0));
    let mut out = source.to_owned();
    for (at, text) in inserts {
        out.insert_str(at, &text);
    }
    Ok(out)
}

/// Every struct literal of the type named `ty` (its path's last segment, or
/// `Self` inside its `impl`) loses its `field`, when that field sits alone on
/// its line: the whole line goes, so a second run rewrites nothing. A field
/// sharing a line with others is left for a reader (19 Dec: limits retired
/// from a type with many test literals).
///
/// # Errors
///
/// [`CouldNotLook`] when the source does not parse.
pub fn remove_struct_field(
    source: &str,
    edition: Edition,
    ty: &str,
    field: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut cuts: Vec<std::ops::Range<usize>> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::RecordExpr::cast)
        .filter(|literal| literal_of(literal, ty))
        .filter_map(|literal| {
            let item = literal
                .record_expr_field_list()?
                .fields()
                .find(|item| item.field_name().is_some_and(|name| name.text() == field))?;
            let start = usize::from(item.syntax().text_range().start());
            let end = usize::from(item.syntax().text_range().end());
            let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
            let line_end = source[end..].find('\n').map_or(source.len(), |at| end + at);
            let rest = source[end..line_end].trim();
            if !source[line_start..start].trim().is_empty() || !(rest.is_empty() || rest == ",") {
                return None;
            }
            Some(line_start..(line_end + 1).min(source.len()))
        })
        .collect();
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.start));
    let mut out = source.to_owned();
    for cut in cuts {
        out.replace_range(cut, "");
    }
    Ok(out)
}

/// Every or-pattern holding an alternative spelled exactly `after` gains
/// ` | {add}` right after it, unless it already holds `add`: a new variant
/// joining the arms its neighbour decides, so a second run rewrites nothing.
/// A lone pattern (`after =>`) is not an or-pattern and is left for a reader,
/// as are a comment and a string. A `match` where `add` already has an arm of
/// its own is left too: joining it to an earlier arm would move it there and
/// leave its own arm unreachable.
///
/// # Errors
///
/// [`CouldNotLook`] when the source does not parse.
pub fn add_pattern_alternative(
    source: &str,
    edition: Edition,
    after: &str,
    add: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let names_add = |pat: &ast::Pat| {
        pat.syntax().text() == add
            || ast::OrPat::cast(pat.syntax().clone())
                .is_some_and(|or| or.pats().any(|alt| alt.syntax().text() == add))
    };
    let mut inserts: Vec<usize> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::OrPat::cast)
        .filter(|or| !or.pats().any(|pat| pat.syntax().text() == add))
        .filter(|or| {
            !or.syntax()
                .ancestors()
                .find_map(ast::MatchArmList::cast)
                .is_some_and(|arms| {
                    arms.arms()
                        .filter_map(|arm| arm.pat())
                        .any(|pat| names_add(&pat))
                })
        })
        .flat_map(|or| {
            or.pats()
                .filter(|pat| pat.syntax().text() == after)
                .map(|pat| usize::from(pat.syntax().text_range().end()))
                .collect::<Vec<_>>()
        })
        .collect();
    inserts.sort_unstable_by(|a, b| b.cmp(a));
    let mut out = source.to_owned();
    for at in inserts {
        out.insert_str(at, &format!(" | {add}"));
    }
    Ok(out)
}

/// Whether `literal` builds the type named `ty`: its path's last segment, or
/// `Self` inside an `impl` of that type.
fn literal_of(literal: &ast::RecordExpr, ty: &str) -> bool {
    let Some(segment) = literal.path().and_then(|path| path.segment()) else {
        return false;
    };
    let spelled = segment.syntax().text();
    spelled == ty
        || (spelled == "Self"
            && literal
                .syntax()
                .ancestors()
                .find_map(ast::Impl::cast)
                .and_then(|item| item.self_ty())
                .is_some_and(|self_ty| {
                    self_ty.syntax().text().to_string().rsplit("::").next() == Some(ty)
                }))
}

/// Keep only the first `keep` arguments of every call whose callee is one of
/// `from`'s paths, deleting the rest and the separators before them (S1,
/// 18 Dec: a bound argument dropped when its read stops being bounded). The
/// callee is matched exactly as [`redirect_calls`] matches it, so a `use`, a
/// comment, a string, a longer path or a method of the same name is kept, and
/// every byte outside a cut argument list prints back identical. A call
/// inside a macro's arguments is not seen (a token tree, not a call).
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn keep_leading_arguments(
    source: &str,
    edition: Edition,
    from: &[&str],
    keep: usize,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        let Some(path) = callee.path() else {
            continue;
        };
        let written: String = path
            .syntax()
            .text()
            .to_string()
            .split_whitespace()
            .collect();
        if !from.contains(&written.as_str()) {
            continue;
        }
        let Some(list) = call.arg_list() else {
            continue;
        };
        let args: Vec<ast::Expr> = list.args().collect();
        if args.len() <= keep || keep == 0 {
            continue;
        }
        // From the end of the last kept argument to the end of the last one:
        // the commas, whitespace and dropped arguments between them.
        let start = usize::from(args[keep - 1].syntax().text_range().end());
        let end = usize::from(args[args.len() - 1].syntax().text_range().end());
        cuts.push(start..end);
    }
    if cuts.is_empty() {
        return Ok(source.to_owned());
    }
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.start));
    let mut out = source.to_owned();
    for cut in cuts {
        out.replace_range(cut, "");
    }
    Ok(out)
}

/// Every call `from(<binding>, || BODY)` of a scope-installing function, for a
/// binding named in `bindings`, becomes `BODY` (schema 1.25, CLOUD-2904 AU30):
/// a scope no reader asks any more. A call that is a statement leaves its
/// block's statements in place; a block that is one expression leaves that
/// expression. The `let` making the binding goes with the call when nothing
/// else in the function names it. A scope built in place, a closure taking an
/// argument and a method of the same name are kept.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn drop_scope_calls(
    source: &str,
    edition: Edition,
    from: &[&str],
    bindings: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
    {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        if !from.contains(&spelled(&callee.syntax().to_string()).as_str()) {
            continue;
        }
        let args: Vec<ast::Expr> = call.arg_list().map_or_default(|list| list.args().collect());
        let [ast::Expr::PathExpr(scope), ast::Expr::ClosureExpr(closure)] = args.as_slice() else {
            continue;
        };
        let binding = scope.syntax().to_string();
        if !bindings.contains(&binding.as_str())
            || closure
                .param_list()
                .is_some_and(|params| params.params().next().is_some())
        {
            continue;
        }
        let Some(body) = closure.body() else {
            continue;
        };
        let statement = call.syntax().parent().and_then(ast::ExprStmt::cast);
        let range = statement
            .as_ref()
            .map_or_else(|| call.syntax().text_range(), |it| it.syntax().text_range());
        edits.push((
            usize::from(range.start())..usize::from(range.end()),
            unscoped(&body, statement.is_some(), call.syntax().parent()),
        ));
        edits.extend(
            binding_read_once(scope.syntax(), &binding).map(|binding| (binding, String::new())),
        );
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// A scope closure's `body` where its call stood: a `statement`, or a value in
/// `parent`.
fn unscoped(body: &ast::Expr, statement: bool, parent: Option<ra_ap_syntax::SyntaxNode>) -> String {
    let text = body.syntax().to_string();
    if let ast::Expr::BlockExpr(block) = body
        && let Some(list) = block.stmt_list()
    {
        let tail = list.tail_expr();
        if statement {
            let inner = text
                .strip_prefix('{')
                .and_then(|text| text.strip_suffix('}'))
                .map_or_else(|| text.clone(), |inner| inner.trim().to_owned());
            return if tail.is_some() {
                format!("{inner};")
            } else {
                inner
            };
        }
        return match tail {
            Some(tail) if list.statements().next().is_none() => tail.syntax().to_string(),
            _ => text,
        };
    }
    if statement {
        return format!("{text};");
    }
    let chained = parent.is_some_and(|parent| {
        ast::MethodCallExpr::can_cast(parent.kind())
            || ast::FieldExpr::can_cast(parent.kind())
            || ast::TryExpr::can_cast(parent.kind())
            || ast::RefExpr::can_cast(parent.kind())
    });
    let binds_looser = matches!(
        body,
        ast::Expr::BinExpr(_)
            | ast::Expr::RefExpr(_)
            | ast::Expr::PrefixExpr(_)
            | ast::Expr::CastExpr(_)
            | ast::Expr::ClosureExpr(_)
            | ast::Expr::RangeExpr(_)
    );
    if chained && binds_looser {
        format!("({text})")
    } else {
        text
    }
}

/// The `let` binding `name` in the function around `used`, with the whitespace
/// before it, where `used` is the only place that function names it.
fn binding_read_once(
    used: &ra_ap_syntax::SyntaxNode,
    name: &str,
) -> Option<std::ops::Range<usize>> {
    use ra_ap_syntax::SyntaxKind;
    let function = used.ancestors().find_map(ast::Fn::cast)?;
    let named = function
        .syntax()
        .descendants_with_tokens()
        .filter_map(ra_ap_syntax::NodeOrToken::into_token)
        .filter(|token| token.kind() == SyntaxKind::IDENT && token.text() == name)
        .count();
    let binding = function
        .syntax()
        .descendants()
        .filter_map(ast::LetStmt::cast)
        .find(|binding| {
            binding
                .pat()
                .is_some_and(|pat| pat.syntax().to_string() == name)
        })?;
    let range = binding.syntax().text_range();
    let start = binding
        .syntax()
        .first_token()
        .and_then(|token| token.prev_token())
        .filter(|before| before.kind() == SyntaxKind::WHITESPACE)
        .map_or_else(|| range.start(), |before| before.text_range().start());
    // The binding itself, and the one use the caller is taking out.
    (named == 2).then(|| usize::from(start)..usize::from(range.end()))
}

/// Every call `from(ARG, || BODY)` of a scope-installing function rewritten
/// to `{ let <bind> = <ctor>(ARG); BODY }` (schema 1.10, CLOUD-2904 AU19): a
/// scope a case once installed becomes a value the case holds and passes.
/// Calls inside a macro's arguments (`assert_eq!(from(..), x)`) are rewritten
/// too. A call whose second argument is not a closure taking nothing is kept;
/// a call inside another matched call waits for a re-run.
///
/// # Errors
///
/// When `source` does not parse.
pub fn inline_scope_calls(
    source: &str,
    edition: Edition,
    from: &[&str],
    (bind, ctor): (&str, &str),
) -> Result<String, CouldNotLook> {
    use ra_ap_syntax::SyntaxKind;
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut found: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        let Some(path) = callee.path() else {
            continue;
        };
        let written: String = path
            .syntax()
            .text()
            .to_string()
            .split_whitespace()
            .collect();
        let Some(list) = call.arg_list() else {
            continue;
        };
        if from.contains(&written.as_str())
            && let Some(text) =
                scoped_body(&list.syntax().text().to_string(), edition, (bind, ctor))
        {
            let range = call.syntax().text_range();
            found.push((usize::from(range.start())..usize::from(range.end()), text));
        }
    }
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for at in 0..items.len() {
            // The longest spelling wins: `rest::f` also ends `crate::rest::f`,
            // and taking it would leave `crate::` behind the rewrite.
            let Some(start) = from
                .iter()
                .filter_map(|name| path_start(&items, at, name))
                .min()
            else {
                continue;
            };
            let Some(args) = items.get(at + 1).and_then(|next| next.as_node()) else {
                continue;
            };
            if args
                .first_token()
                .is_none_or(|open| open.kind() != SyntaxKind::L_PAREN)
            {
                continue;
            }
            let Some(text) = scoped_body(&args.text().to_string(), edition, (bind, ctor)) else {
                continue;
            };
            let begin = usize::from(items[start].text_range().start());
            let end = usize::from(args.text_range().end());
            found.push((begin..end, text));
        }
    }
    // The outermost call of a nest is rewritten; one inside it waits for a
    // re-run, which sees it in the rewritten text.
    let outer: Vec<(std::ops::Range<usize>, String)> = found
        .iter()
        .filter(|(range, _)| {
            !found.iter().any(|(other, _)| {
                other != range && other.start <= range.start && range.end <= other.end
            })
        })
        .cloned()
        .collect();
    let mut cuts = outer;
    cuts.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    cuts.dedup_by_key(|(range, _)| range.start);
    let mut out = source.to_owned();
    for (range, text) in cuts {
        out.replace_range(range, &text);
    }
    Ok(out)
}

/// [`add_leading_argument`] undone for `function` (schema 1.10): its
/// definition loses its first parameter, and each bare call of it (a macro's
/// arguments included) its first argument. A method of the same name and a
/// qualified call of another path are left.
///
/// ONLY WHAT `only` NAMES GOES: a first parameter whose pattern, or a first
/// argument whose text (whitespace ignored), is one of `only`. Anything else
/// stays, so a re-run that finds the threaded value gone cuts nothing; an
/// unconditional cut took the real first argument on the second pass.
///
/// # Errors
///
/// When `source` does not parse.
pub fn drop_leading_argument(
    source: &str,
    edition: Edition,
    function: &str,
    only: &[&str],
) -> Result<String, CouldNotLook> {
    drop_argument_at(source, edition, function, only, 0)
}

/// [`drop_leading_argument`] at position `at` (schema 1.19): the parameter and
/// each bare call's argument at `at` go, with the comma before them where they
/// are not first, so a value a function takes twice (the run's cache, and
/// `cache.files()` beside it) is taken once. Only a pattern or text `only`
/// names goes, so a re-run, which finds the next argument at `at`, cuts
/// nothing. A macro's tokens are cut only at the first position.
///
/// # Errors
///
/// When `source` does not parse.
pub fn drop_argument_at(
    source: &str,
    edition: Edition,
    function: &str,
    only: &[&str],
    at: usize,
) -> Result<String, CouldNotLook> {
    let named = |text: String| {
        let text: String = text.split_whitespace().collect();
        only.iter()
            .any(|kept| kept.split_whitespace().collect::<String>() == text)
    };
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    // From the item's start to the next item's start: the item, its comma and
    // the whitespace after it. The last of a list, not first, goes from the
    // item before it's end, taking the comma before it; a lone item takes
    // itself alone.
    let cut_of = |nodes: &[ra_ap_syntax::SyntaxNode]| {
        let item = nodes.get(at)?;
        let range = match (
            nodes.get(at + 1),
            at.checked_sub(1).and_then(|before| nodes.get(before)),
        ) {
            (Some(next), _) => {
                usize::from(item.text_range().start())..usize::from(next.text_range().start())
            }
            (None, Some(before)) => {
                usize::from(before.text_range().end())..usize::from(item.text_range().end())
            }
            (None, None) => {
                usize::from(item.text_range().start())..usize::from(item.text_range().end())
            }
        };
        Some(range)
    };
    for item in root.descendants().filter_map(ast::Fn::cast) {
        if item.name().is_none_or(|name| name.text() != function) {
            continue;
        }
        let Some(list) = item.param_list() else {
            continue;
        };
        let params: Vec<ast::Param> = list.params().collect();
        if params
            .get(at)
            .and_then(ast::Param::pat)
            .is_some_and(|pat| named(pat.syntax().text().to_string()))
        {
            let nodes: Vec<_> = params.iter().map(|param| param.syntax().clone()).collect();
            cuts.extend(cut_of(&nodes));
        }
    }
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        let written: String = callee
            .syntax()
            .text()
            .to_string()
            .split_whitespace()
            .collect();
        if written != function {
            continue;
        }
        let Some(list) = call.arg_list() else {
            continue;
        };
        let args: Vec<ast::Expr> = list.args().collect();
        if args
            .get(at)
            .is_some_and(|arg| named(arg.syntax().text().to_string()))
        {
            let nodes: Vec<_> = args.iter().map(|arg| arg.syntax().clone()).collect();
            cuts.extend(cut_of(&nodes));
        }
    }
    cuts.extend(
        leading_in_macros(&root, function)
            .into_iter()
            .filter(|_| at == 0)
            .filter(|cut| {
                source
                    .get(cut.clone())
                    .is_some_and(|text| named(text.trim_end().trim_end_matches(',').to_owned()))
            }),
    );
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.start));
    cuts.dedup_by_key(|cut| cut.start);
    let mut out = source.to_owned();
    for cut in cuts {
        out.replace_range(cut, "");
    }
    Ok(out)
}

/// Each call of `function` whose first argument's text (whitespace ignored)
/// is one of `from` has that argument respelled `to` (schema 1.11). A call
/// matches as [`add_leading_argument`]'s do: its path ends in `function`'s
/// segments with only `crate`, `self` or `super` before them. The
/// definition, a method of the same name and a call of another path are left; a bare call inside a macro's tokens is respelled like any
/// other (18 Dec). `to` outside `from` makes
/// a re-run rewrite nothing. A non-empty `within` respells only the calls
/// inside a function of one of those names (schema 1.13): the binding `to`
/// names exists where it was bound, not across the file. A `from` text with
/// top-level commas (`a, b`) names that many leading arguments of a parsed
/// call, matched and replaced by `to` together; inside a macro's tokens only a
/// single first argument is matched.
///
/// # Errors
///
/// When `source` does not parse.
pub fn respell_leading_argument(
    source: &str,
    edition: Edition,
    function: &str,
    (from, to, within): (&[&str], &str, &[&str]),
) -> Result<String, CouldNotLook> {
    respell_leading_arguments(source, edition, &[function], (from, to, within))
}

/// [`respell_leading_argument`] for every one of `functions`, over ONE parse
/// of `source` (CLOUD-2904): the per-function form re-parsed the whole file
/// once per name, so a step naming 300 functions over a 40,000-line file never
/// finished. A call is respelled where its callee names any of `functions`.
///
/// # Errors
///
/// When `source` does not parse.
pub fn respell_leading_arguments(
    source: &str,
    edition: Edition,
    functions: &[&str],
    (from, to, within): (&[&str], &str, &[&str]),
) -> Result<String, CouldNotLook> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    let functions: Vec<&str> = functions
        .iter()
        .copied()
        .filter(|function| {
            let last = function.rsplit("::").next().unwrap_or(function);
            source.contains(last.trim())
        })
        .collect();
    if functions.is_empty() {
        return Ok(source.to_owned());
    }
    let names: Vec<String> = functions
        .iter()
        .map(|function| squeezed(function))
        .collect();
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
    {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        // THE SAME CALLEE MATCH AS `add_leading_argument` ([`names_function`]):
        // `record::f` names `crate::record::f` too, so a recipe that threads a
        // qualified name can respell the calls it threaded (20 Dec).
        if !callee
            .path()
            .is_some_and(|path| names.iter().any(|function| names_function(&path, function)))
        {
            continue;
        }
        let inside = call
            .syntax()
            .ancestors()
            .filter_map(ast::Fn::cast)
            .any(|item| {
                item.name()
                    .is_some_and(|name| within.iter().any(|named| name.text() == *named))
            });
        if !within.is_empty() && !inside {
            continue;
        }
        let Some(list) = call.arg_list() else {
            continue;
        };
        let args: Vec<ast::Expr> = list.args().collect();
        // A RUN OF LEADING ARGUMENTS (21 Dec): a `from` text with top-level
        // commas names that many arguments, matched and respelled together,
        // so two values one value now carries (`cache.stores(),
        // cache.files()`) become that one value.
        for named in from {
            let count = top_level_arguments(named);
            let (Some(opening), Some(closing)) = (args.first(), args.get(count.saturating_sub(1)))
            else {
                continue;
            };
            let span = usize::from(opening.syntax().text_range().start())
                ..usize::from(closing.syntax().text_range().end());
            if squeezed(source.get(span.clone()).unwrap_or_default()) == squeezed(named) {
                spans.push(span);
                break;
            }
        }
    }
    // INSIDE A MACRO'S TOKENS TOO (18 Dec, AU27): the lease cases call
    // `assert_eq!(adjudicate(&live(), ..), ..)`, and 17 of 23 sites sat in an
    // assertion. A call there is tokens, not a `CallExpr`, so the first
    // argument is read up to the first comma at its depth.
    let root = parse.syntax_node();
    let in_macros = functions
        .iter()
        .flat_map(|function| first_arguments_in_macros(&root, function));
    for (span, tree) in in_macros {
        let inside = tree.ancestors().filter_map(ast::Fn::cast).any(|item| {
            item.name()
                .is_some_and(|name| within.iter().any(|named| name.text() == *named))
        });
        if !within.is_empty() && !inside {
            continue;
        }
        let written = squeezed(source.get(span.clone()).unwrap_or_default());
        if from.iter().any(|named| squeezed(named) == written) {
            spans.push(span);
        }
    }
    spans.sort_by_key(|span| std::cmp::Reverse(span.start));
    spans.dedup();
    let mut out = source.to_owned();
    for span in spans {
        out.replace_range(span, to);
    }
    Ok(out)
}

/// The argument at position `at` of every bare call of `functions` (the same
/// callee match as [`respell_leading_arguments`]) becomes a borrow: `&` written
/// before it, unless it already is one. A parameter that stopped consuming its
/// value takes it by reference, and each call lends it (CLOUD-2904, schema
/// 1.23). A call with fewer arguments, a method of the same name and another
/// path's function are left; `within`, when not empty, limits it to calls
/// inside functions of those names.
///
/// # Errors
///
/// When `source` does not parse.
pub fn borrow_arguments(
    source: &str,
    edition: Edition,
    functions: &[&str],
    (at, within): (usize, &[&str]),
) -> Result<String, CouldNotLook> {
    let functions: Vec<&str> = functions
        .iter()
        .copied()
        .filter(|function| source.contains(function.rsplit("::").next().unwrap_or(function).trim()))
        .collect();
    if functions.is_empty() {
        return Ok(source.to_owned());
    }
    let names: Vec<String> = functions
        .iter()
        .map(|function| function.split_whitespace().collect())
        .collect();
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut starts: Vec<usize> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
    {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        if !callee
            .path()
            .is_some_and(|path| names.iter().any(|function| names_function(&path, function)))
        {
            continue;
        }
        let inside = call
            .syntax()
            .ancestors()
            .filter_map(ast::Fn::cast)
            .any(|item| {
                item.name()
                    .is_some_and(|name| within.iter().any(|named| name.text() == *named))
            });
        if !within.is_empty() && !inside {
            continue;
        }
        let Some(argument) = call.arg_list().and_then(|list| list.args().nth(at)) else {
            continue;
        };
        if matches!(argument, ast::Expr::RefExpr(_)) {
            continue;
        }
        starts.push(usize::from(argument.syntax().text_range().start()));
    }
    starts.sort_unstable_by_key(|start| std::cmp::Reverse(*start));
    starts.dedup();
    let mut out = source.to_owned();
    for start in starts {
        out.insert(start, '&');
    }
    Ok(out)
}

/// How many arguments `text` spells: one more than its commas outside any
/// bracket or string. `(a, b)` is one argument; `a, b` is two.
fn top_level_arguments(text: &str) -> usize {
    let (mut depth, mut quoted, mut escaped, mut count) = (0_usize, false, false, 1);
    for c in text.chars() {
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => count += 1,
            _ => {}
        }
    }
    count
}

/// The first argument of each bare call of `function` inside a macro's token
/// trees, for [`respell_leading_argument`]: its span (its first token to its
/// last before the comma at its depth) and the token tree it sits in.
fn first_arguments_in_macros(
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
) -> Vec<(std::ops::Range<usize>, ra_ap_syntax::SyntaxNode)> {
    use ra_ap_syntax::SyntaxKind;
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    let mut found = Vec::new();
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for at in 0..items.len() {
            let Some(start) = path_start(&items, at, function) else {
                continue;
            };
            let bare = bare_in_tokens(&items, start);
            let Some(args) = items.get(at + 1).and_then(|next| next.as_node()) else {
                continue;
            };
            if !bare
                || args
                    .first_token()
                    .is_none_or(|open| open.kind() != SyntaxKind::L_PAREN)
            {
                continue;
            }
            let inner: Vec<_> = args
                .children_with_tokens()
                .filter(|item| !trivia(item.kind()))
                .collect();
            let Some(comma) = inner
                .iter()
                .position(|item| item.kind() == SyntaxKind::COMMA)
            else {
                continue;
            };
            let (Some(first), Some(last)) = (
                inner.get(1),
                comma.checked_sub(1).and_then(|at| inner.get(at)),
            ) else {
                continue;
            };
            if comma < 2 {
                continue;
            }
            found.push((
                usize::from(first.text_range().start())..usize::from(last.text_range().end()),
                tree.clone(),
            ));
        }
    }
    found
}

/// The first-argument spans of `function`'s bare calls inside macro token
/// trees, for [`drop_leading_argument`].
fn leading_in_macros(
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
) -> Vec<std::ops::Range<usize>> {
    use ra_ap_syntax::SyntaxKind;
    let mut cuts = Vec::new();
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for at in 0..items.len() {
            let Some(start) = path_start(&items, at, function) else {
                continue;
            };
            let bare = bare_in_tokens(&items, start);
            let Some(args) = items.get(at + 1).and_then(|next| next.as_node()) else {
                continue;
            };
            if !bare
                || args
                    .first_token()
                    .is_none_or(|open| open.kind() != SyntaxKind::L_PAREN)
            {
                continue;
            }
            // The tokens after `(` up to the first comma at this depth: a
            // nested tree is one item, so a comma inside it is not counted.
            let inner: Vec<_> = args
                .children_with_tokens()
                .filter(|item| !trivia(item.kind()))
                .collect();
            let Some(comma) = inner
                .iter()
                .position(|item| item.kind() == SyntaxKind::COMMA)
            else {
                continue;
            };
            let (Some(first), Some(next)) = (inner.get(1), inner.get(comma + 1)) else {
                continue;
            };
            cuts.push(
                usize::from(first.text_range().start())..usize::from(next.text_range().start()),
            );
        }
    }
    cuts
}

/// `{ let <bind> = <ctor>(ARG); BODY }` for an argument list `(ARG, || BODY)`,
/// or `None` where the list is not one argument and a closure taking nothing.
fn scoped_body(list: &str, edition: Edition, (bind, ctor): (&str, &str)) -> Option<String> {
    let wrapped = format!("fn _scope() {{ _scope{list}; }}");
    let parse = batten_facts::source::rust_parse(&wrapped, edition.parser());
    if !parse.errors().is_empty() {
        return None;
    }
    let call = parse
        .syntax_node()
        .descendants()
        .find_map(ast::CallExpr::cast)?;
    let args: Vec<ast::Expr> = call.arg_list()?.args().collect();
    let [arg, ast::Expr::ClosureExpr(closure)] = args.as_slice() else {
        return None;
    };
    if closure.param_list()?.params().next().is_some() {
        return None;
    }
    let body = closure.body()?;
    let inner = match &body {
        ast::Expr::BlockExpr(block) => {
            let text = block.syntax().text().to_string();
            text.trim()
                .strip_prefix('{')?
                .strip_suffix('}')?
                .trim()
                .to_owned()
        }
        other => other.syntax().text().to_string(),
    };
    Some(format!(
        "{{ let {bind} = {ctor}({}); {inner} }}",
        arg.syntax().text()
    ))
}

/// What a whole-file read's text is used for, read off its first consumer
/// (S1, CLOUD-2904): the streamed form each eager read moves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReadUse {
    /// Parsed as a document (`toml::`, `serde_json::`, `yaml`, `Document`,
    /// `.parse`): the S2/S3 stream parsers.
    Parse,
    /// Folded by line (`.lines()`): `fsio::stream::fold_lines`.
    Lines,
    /// Tested for a prefix (`.starts_with`): `fsio::stream::begins_with`.
    Prefix,
    /// Tested for a substring or match (`.contains`, `.find`, a regex): a
    /// streamed matcher.
    Match,
    /// Compared whole (`==`, `!=`, `assert_eq!`): `fsio::stream::holds` or
    /// `same_contents`.
    Compare,
    /// Fed to a digest (`hasher.update(&bytes)`): streamed into the hasher
    /// chunk by chunk.
    Digest,
    /// The function's own result: the stream moves up to its callers.
    Returned,
    /// Changed in place and written back (`push_str`, `replace_range`): a
    /// read-modify-write.
    Edit,
    /// An argument to a function of the crate's own (`nth_field(&text, ..)`):
    /// that function is the consumer, and takes the stream instead.
    Passed,
    /// Kept whole: pushed into a collection, put in a tuple or a struct, or
    /// collected. Read and judged.
    Stored,
    /// Anything else: read and judged.
    Whole,
}

/// Each call in `source` spelled as one of `calls` (a whole-file read,
/// `fsio::read_to_string`), with its byte offset and the [`ReadUse`] its first
/// consumer makes of the text. The text is followed through `?`, `.unwrap()`,
/// `.ok()` and the like to the `let` it binds, then to that binding's first use
/// later in the same function.
///
/// Counting only: nothing is rewritten.
#[must_use]
pub fn read_uses(source: &str, edition: Edition, calls: &[&str]) -> Vec<(usize, ReadUse)> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let root = parse.syntax_node();
    let mut found = Vec::new();
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        let spelled_callee = spelled(&callee.syntax().to_string());
        if !calls
            .iter()
            .any(|want| spelled_callee.ends_with(&spelled(want)))
        {
            continue;
        }
        let text = text_of(&call);
        let at = usize::from(call.syntax().text_range().start());
        found.push((at, read_use_of(&text)));
    }
    found.extend(macro_reads(&root, calls));
    found.sort_by_key(|(at, _)| *at);
    found
}

/// The expression that is the read's text: `call` climbed through its
/// adapters (`?`, `.unwrap()`, `.ok()`, `.context(..)`, an `or_else`
/// alternative).
fn text_of(call: &ast::CallExpr) -> ra_ap_syntax::SyntaxNode {
    let mut text = call.syntax().clone();
    {
        while let Some(up) = text.parent() {
            // The body of an `or_else(|_| ..)` alternative is the chain's own
            // text: carry on from the method call it is the argument of.
            if let Some(closure) = ast::ClosureExpr::cast(up.clone())
                && closure.body().is_some_and(|body| body.syntax() == &text)
                && let Some(chain) = closure
                    .syntax()
                    .parent()
                    .and_then(|args| args.parent())
                    .and_then(ast::MethodCallExpr::cast)
                && chain.name_ref().is_some_and(|name| {
                    matches!(
                        name.text().to_string().as_str(),
                        "or_else" | "unwrap_or_else"
                    )
                })
            {
                text = chain.syntax().clone();
                continue;
            }
            let adapts = ast::TryExpr::can_cast(up.kind())
                || ast::MethodCallExpr::cast(up.clone()).is_some_and(|method| {
                    method
                        .receiver()
                        .is_some_and(|receiver| receiver.syntax() == &text)
                        && method.name_ref().is_some_and(|name| {
                            matches!(
                                name.text().to_string().as_str(),
                                "unwrap"
                                    | "expect"
                                    | "ok"
                                    | "unwrap_or_default"
                                    | "context"
                                    | "with_context"
                                    | "map_err"
                                    | "unwrap_or_else"
                                    | "unwrap_or"
                                    | "or_else"
                                    | "or"
                            )
                        })
                });
            if !adapts {
                break;
            }
            text = up;
        }
    }
    text
}

/// The reads inside macro arguments. A MACRO'S ARGUMENTS ARE A TOKEN TREE,
/// never parsed as calls: a read inside `assert_eq!(..)` is found token by
/// token, so it is not missed. A string token is one token, so a spelling
/// inside a literal never matches.
fn macro_reads(root: &ra_ap_syntax::SyntaxNode, calls: &[&str]) -> Vec<(usize, ReadUse)> {
    let mut found = Vec::new();
    for mac in root.descendants().filter_map(ast::MacroCall::cast) {
        let Some(tree) = mac.token_tree() else {
            continue;
        };
        let compares = mac.path().is_some_and(|path| {
            let path = path.syntax().to_string();
            path.ends_with("assert_eq") || path.ends_with("assert_ne")
        });
        let tokens: Vec<ra_ap_syntax::SyntaxToken> = tree
            .syntax()
            .descendants_with_tokens()
            .filter_map(ra_ap_syntax::NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia())
            .collect();
        // The tokens' texts joined, with each token's start in the joined text.
        let mut joined = String::new();
        let mut starts = Vec::with_capacity(tokens.len());
        for token in &tokens {
            starts.push(joined.len());
            joined.push_str(token.text());
        }
        for want in calls {
            let needle = format!("{}(", spelled(want));
            for (offset, _) in joined.match_indices(&needle) {
                // On a token boundary, and not the tail of a longer path.
                let Ok(first) = starts.binary_search(&offset) else {
                    continue;
                };
                if joined[..offset].ends_with(':') {
                    continue;
                }
                let at = usize::from(tokens[first].text_range().start());
                found.push((
                    at,
                    if compares {
                        ReadUse::Compare
                    } else {
                        ReadUse::Whole
                    },
                ));
            }
        }
    }
    found
}

/// The [`ReadUse`] of the expression `text`: its own consumer, or, where it
/// is bound (a `let`, an `if let`, a closure parameter), the binding's first
/// use in the binding's scope.
fn read_use_of(text: &ra_ap_syntax::SyntaxNode) -> ReadUse {
    let Some(parent) = text.parent() else {
        return ReadUse::Whole;
    };
    // `let <pat> = text;` or `let <pat> = text else { .. };`
    if let Some(stmt) = ast::LetStmt::cast(parent.clone()) {
        let (Some(pat), Some(body)) = (
            stmt.pat(),
            stmt.syntax().ancestors().find_map(ast::Fn::cast),
        ) else {
            return ReadUse::Whole;
        };
        let after = stmt.syntax().text_range().end();
        return first_use(&pat, body.syntax(), after);
    }
    // `if let <pat> = text { .. }` / `while let`: the branch it binds.
    if let Some(bound) = ast::LetExpr::cast(parent.clone()) {
        let (Some(pat), Some(branch)) =
            (
                bound.pat(),
                bound.syntax().ancestors().skip(1).find(|up| {
                    ast::IfExpr::can_cast(up.kind()) || ast::WhileExpr::can_cast(up.kind())
                }),
            )
        else {
            return ReadUse::Whole;
        };
        return first_use(&pat, &branch, bound.syntax().text_range().end());
    }
    // `text.and_then(|bound| ..)`: the closure's parameter, in its body.
    if let Some(method) = ast::MethodCallExpr::cast(parent.clone())
        && method
            .receiver()
            .is_some_and(|receiver| receiver.syntax() == text)
        && method.name_ref().is_some_and(|name| {
            matches!(
                name.text().to_string().as_str(),
                "and_then"
                    | "map"
                    | "map_or"
                    | "map_or_else"
                    | "is_some_and"
                    | "is_ok_and"
                    | "filter"
                    | "inspect"
                    | "then"
            )
        })
    {
        let closure = method.arg_list().and_then(|args| {
            args.args()
                .find_map(|arg| ast::ClosureExpr::cast(arg.syntax().clone()))
        });
        if let Some(closure) = closure
            && let Some(pat) = closure
                .param_list()
                .and_then(|params| params.params().next())
                .and_then(|param| param.pat())
            && let Some(body) = closure.body()
        {
            return first_use(&pat, body.syntax(), body.syntax().text_range().start());
        }
        return consumer_of(text);
    }
    if returned(text) {
        return ReadUse::Returned;
    }
    consumer_of(text)
}

/// The use the first name `pat` binds gets in `scope`, from `after` on.
fn first_use(
    pat: &ast::Pat,
    scope: &ra_ap_syntax::SyntaxNode,
    after: ra_ap_syntax::TextSize,
) -> ReadUse {
    let Some(bound) = pat.syntax().descendants().find_map(ast::IdentPat::cast) else {
        return ReadUse::Whole;
    };
    let Some(name) = bound.name().map(|name| name.text().to_string()) else {
        return ReadUse::Whole;
    };
    let edited = bound.mut_token().is_some();
    scope
        .descendants()
        .filter_map(ast::NameRef::cast)
        .filter(|used| used.text() == name.as_str() && used.syntax().text_range().start() >= after)
        .find_map(|used| {
            used.syntax()
                .ancestors()
                .find_map(ast::PathExpr::cast)
                .map(|path| {
                    let class = consumer_of(path.syntax());
                    if edited && class == ReadUse::Whole && edits(path.syntax()) {
                        ReadUse::Edit
                    } else {
                        class
                    }
                })
        })
        .unwrap_or(ReadUse::Whole)
}

/// Whether `node` is changed in place: `node.push_str(..)` and the like.
fn edits(node: &ra_ap_syntax::SyntaxNode) -> bool {
    node.parent()
        .and_then(ast::MethodCallExpr::cast)
        .and_then(|method| method.name_ref())
        .is_some_and(|name| {
            matches!(
                name.text().to_string().as_str(),
                "push_str" | "push" | "replace_range" | "insert_str" | "truncate" | "extend"
            )
        })
}

/// Whether `node` is its function's result: the body's tail or a `return`.
fn returned(node: &ra_ap_syntax::SyntaxNode) -> bool {
    let Some(up) = node.parent() else {
        return false;
    };
    if ast::ReturnExpr::can_cast(up.kind()) {
        return true;
    }
    ast::StmtList::cast(up.clone()).is_some_and(|list| {
        list.tail_expr().is_some_and(|tail| tail.syntax() == node)
            && list
                .syntax()
                .parent()
                .and_then(|block| block.parent())
                .is_some_and(|owner| ast::Fn::can_cast(owner.kind()))
    })
}

/// What the immediate consumer of `node` does with it.
fn consumer_of(node: &ra_ap_syntax::SyntaxNode) -> ReadUse {
    let mut at = node.clone();
    // Look through a borrow or a deref: `&text`, `*text`, `text.as_str()`.
    while let Some(up) = at.parent() {
        let through = ast::RefExpr::can_cast(up.kind())
            || ast::PrefixExpr::can_cast(up.kind())
            || ast::ParenExpr::can_cast(up.kind())
            || ast::MethodCallExpr::cast(up.clone()).is_some_and(|method| {
                method.name_ref().is_some_and(|name| {
                    matches!(
                        name.text().to_string().as_str(),
                        "as_str" | "as_bytes" | "trim" | "trim_end"
                    )
                })
            });
        if !through {
            break;
        }
        at = up;
    }
    let Some(up) = at.parent() else {
        return ReadUse::Whole;
    };
    if let Some(method) = ast::MethodCallExpr::cast(up.clone()) {
        let name = method
            .name_ref()
            .map_or_else(String::new, |name| name.text().to_string());
        return match name.as_str() {
            "lines" | "split_terminator" => ReadUse::Lines,
            "starts_with" | "strip_prefix" => ReadUse::Prefix,
            "contains" | "find" | "matches" | "match_indices" | "is_match" => ReadUse::Match,
            "parse" => ReadUse::Parse,
            "eq" | "ne" => ReadUse::Compare,
            "replace" | "replacen" => ReadUse::Edit,
            "push" | "insert" | "extend" | "collect" => ReadUse::Stored,
            _ => ReadUse::Whole,
        };
    }
    // Kept whole: `(path, text)`, `Some((name, text))`, `Struct { text }`,
    // `vec.push(text)`.
    if ast::TupleExpr::can_cast(up.kind())
        || ast::RecordExprField::can_cast(up.kind())
        || ast::ArrayExpr::can_cast(up.kind())
    {
        return ReadUse::Stored;
    }
    // An argument to a method: `hasher.update(&bytes)`.
    if let Some(method) = up
        .ancestors()
        .take(2)
        .find_map(ast::MethodCallExpr::cast)
        .filter(|method| {
            method
                .receiver()
                .is_none_or(|receiver| receiver.syntax() != &at)
        })
        && method.name_ref().is_some_and(|name| {
            matches!(
                name.text().to_string().as_str(),
                "update" | "digest" | "chain_update"
            )
        })
    {
        return ReadUse::Digest;
    }
    if let Some(bin) = ast::BinExpr::cast(up.clone()) {
        return if matches!(
            bin.op_kind(),
            Some(ast::BinaryOp::CmpOp(ast::CmpOp::Eq { .. }))
        ) {
            ReadUse::Compare
        } else {
            ReadUse::Whole
        };
    }
    call_use(&up)
}

/// The [`ReadUse`] where the text is an argument: to a parser, a digest, a
/// matcher, an assertion, or a function of the crate's own.
fn call_use(up: &ra_ap_syntax::SyntaxNode) -> ReadUse {
    let call = up
        .ancestors()
        .take(2)
        .find_map(ast::CallExpr::cast)
        .and_then(|call| call.expr())
        .map_or_else(String::new, |callee| spelled(&callee.syntax().to_string()));
    let parsers = [
        "toml::",
        "serde_json::",
        "yaml",
        "Document",
        "from_str",
        "from_slice",
        "parse",
    ];
    if call.contains("digest") || call.contains("hash") {
        return ReadUse::Digest;
    }
    if parsers.iter().any(|parser| call.contains(parser)) {
        return ReadUse::Parse;
    }
    if call.contains("Regex") || call.contains("is_match") {
        return ReadUse::Match;
    }
    if up
        .ancestors()
        .find_map(ast::MacroCall::cast)
        .and_then(|mac| mac.path())
        .is_some_and(|path| {
            let path = path.syntax().to_string();
            path.ends_with("assert_eq") || path.ends_with("assert_ne")
        })
    {
        return ReadUse::Compare;
    }
    // An argument to a function of the crate's own: that function consumes
    // it. A standard-library callee (`std::fs::write`) is not one.
    if !call.is_empty() && !call.starts_with("std::") && ast::ArgList::can_cast(up.kind()) {
        return ReadUse::Passed;
    }
    ReadUse::Whole
}

/// How many attributes in `source` escape `lint`: each `#[expect(..)]` or
/// `#[allow(..)]` (outer or inner) whose lint list names it, read off the parsed
/// syntax tree (#1276).
///
/// One per attribute, however many times its list repeats the lint. A comment,
/// a string, a doc line naming the lint, and a different lint sharing a prefix
/// (`clippy::disallowed_types_x`) are not escapes, because only an attribute's
/// own token tree is read and each entry is compared whole. A file the parser
/// rejects is counted over the tree it still builds: the count is the ratchet's
/// question, and a partial file is the author's to fix, not a reason to count
/// nothing.
#[must_use]
pub fn lint_escapes(source: &str, edition: Edition, lint: &str) -> usize {
    lint_attributes(source, edition, lint)
        .iter()
        .filter(|found| matches!(found.level.as_str(), "expect" | "allow"))
        .count()
}

/// `source` with every item compiled only under test blanked: each item an
/// outer `#[cfg(test)]` (or a `cfg` whose list names `test` outside a `not`)
/// is on, and the whole file under an inner one. Blanked to spaces with every
/// newline kept, so a line number in the result is the same line in `source`.
///
/// A RATCHET'S PRODUCTION MEASURE (CLOUD-3134). A count over all of `src/`
/// summed production and test-module sites, so a site moved out of a test into
/// production code left the count where it was. Read off the parsed syntax
/// tree, as [`lint_escapes`] is, so a `cfg(test)` in a string or a comment
/// blanks nothing.
#[must_use]
pub fn production_text(source: &str, edition: Edition) -> String {
    let file = batten_facts::source::rust_parse(source, edition.parser()).syntax_node();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    // EVERY ATTRIBUTE NODE, read off its own non-trivia tokens: the parser
    // gives `cfg` a meta node of its own, so a token-tree match (as
    // `lint_attributes` makes) never sees one. A comment or a string is no
    // attribute node, so neither blanks anything.
    for attr in file.descendants().filter_map(ast::Attr::cast) {
        let tokens: Vec<String> = attr
            .syntax()
            .descendants_with_tokens()
            .filter_map(ra_ap_syntax::NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia())
            .map(|token| token.text().to_owned())
            .collect();
        // `#` `[` `cfg` `(` … or `#` `!` `[` `cfg` `(` …
        let start = usize::from(tokens.get(1).is_some_and(|token| token == "!"));
        if tokens.get(start + 2).map(String::as_str) != Some("cfg") {
            continue;
        }
        if !names_test(&tokens[start + 3..]) {
            continue;
        }
        // The attribute's owner: an outer attribute's item, or the file an
        // inner one opens.
        let Some(owner) = attr.syntax().parent() else {
            continue;
        };
        let range = owner.text_range();
        ranges.push(usize::from(range.start())..usize::from(range.end()));
    }
    let mut out: Vec<u8> = source.as_bytes().to_vec();
    for range in ranges {
        for byte in out.get_mut(range).into_iter().flatten() {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    // Only ASCII spaces replaced bytes, and only whole items' byte ranges, so
    // the result stays UTF-8: a multi-byte character is blanked whole or not at
    // all, since an item boundary never falls inside one.
    String::from_utf8(out).unwrap_or_default()
}

/// Whether a `cfg` attribute's list names `test` outside a `not(..)`: `test`,
/// `all(test, ..)` and `any(test, ..)` do; `not(test)` does not.
fn names_test(tokens: &[String]) -> bool {
    let mut negated_depth: Vec<usize> = Vec::new();
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "(" => {
                depth += 1;
                if at > 0 && tokens[at - 1] == "not" {
                    negated_depth.push(depth);
                }
            }
            ")" => {
                if negated_depth.last() == Some(&depth) {
                    negated_depth.pop();
                }
                depth = depth.saturating_sub(1);
            }
            "test" if negated_depth.is_empty() => return true,
            _ => {}
        }
    }
    false
}

/// A lint-level attribute naming a lint, as [`lint_attributes`] finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintAttribute {
    /// The 1-based line the attribute opens on.
    pub line: usize,
    /// Its level: `expect`, `allow`, `warn`, `deny` or `forbid`.
    pub level: String,
    /// The attribute's whole source text, `#[` to `]`.
    pub text: String,
}

/// Every lint-level attribute in `source` (outer or inner, any of the five
/// levels) whose lint list names `lint`, in source order, read off the parsed
/// syntax tree.
///
/// The census's reader (#1276): a text scan read an attribute spelled inside a
/// string literal or a raw string as a row, and a parse cannot. The same
/// comparison as [`lint_escapes`]: each list entry whole, whitespace removed.
#[must_use]
pub fn lint_attributes(source: &str, edition: Edition, lint: &str) -> Vec<LintAttribute> {
    let wanted: String = lint.split_whitespace().collect();
    batten_facts::source::rust_parse(source, edition.parser())
        .syntax_node()
        .descendants()
        .filter_map(ast::TokenTreeMeta::cast)
        .filter_map(|meta| {
            let attr = meta
                .syntax()
                .parent()
                .filter(|parent| ast::Attr::can_cast(parent.kind()))?;
            let level = meta.path()?.syntax().text().to_string();
            if !matches!(
                level.as_str(),
                "expect" | "allow" | "warn" | "deny" | "forbid"
            ) {
                return None;
            }
            let tree = meta.token_tree()?;
            // The list's entries at its own depth, each the run of its
            // non-trivia tokens between commas; the outer parentheses are the
            // tree's first and last tokens.
            let mut entries = vec![String::new()];
            for child in tree.syntax().children_with_tokens() {
                match child {
                    ra_ap_syntax::NodeOrToken::Token(token) => {
                        let text = token.text();
                        if token.kind().is_trivia() || text == "(" || text == ")" {
                            continue;
                        }
                        if text == "," {
                            entries.push(String::new());
                        } else if let Some(entry) = entries.last_mut() {
                            entry.push_str(text);
                        }
                    }
                    ra_ap_syntax::NodeOrToken::Node(node) => {
                        if let Some(entry) = entries.last_mut() {
                            entry.push_str(&node.text().to_string());
                        }
                    }
                }
            }
            if !entries.contains(&wanted) {
                return None;
            }
            let start = usize::from(attr.text_range().start());
            Some(LintAttribute {
                line: source[..start].matches('\n').count() + 1,
                level,
                text: attr.text().to_string(),
            })
        })
        .collect()
}

/// Every leaf a `use` tree imports, as its full path with whitespace removed and
/// any rename after ` as `: `use a::{b::{X}, self, Y as _};` yields `a::b::X`,
/// `a`, `a::Y as _`. A glob leaf is `<prefix>::*`.
fn use_leaves(tree: &ast::UseTree, prefix: &str, out: &mut BTreeSet<String>) {
    let squeezed = |text: String| text.split_whitespace().collect::<String>();
    let path = tree
        .path()
        .map(|path| squeezed(path.syntax().text().to_string()));
    let full = match (prefix.is_empty(), path.as_deref()) {
        (_, Some("self") | None) => prefix.to_owned(),
        (true, Some(path)) => path.to_owned(),
        (false, Some(path)) => format!("{prefix}::{path}"),
    };
    if let Some(list) = tree.use_tree_list() {
        for inner in list.use_trees() {
            use_leaves(&inner, &full, out);
        }
    } else if tree.star_token().is_some() {
        out.insert(format!("{full}::*"));
    } else {
        // `as _` or `as Name`: the alias is what follows the keyword.
        match tree.rename() {
            Some(rename) => {
                let text = squeezed(rename.syntax().text().to_string());
                let alias = text.strip_prefix("as").unwrap_or(&text);
                out.insert(format!("{full} as {alias}"));
            }
            None => {
                out.insert(full);
            }
        }
    }
}

/// The leaves the `use` items among `items` import, together.
fn held_leaves(items: &[ast::Item]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in items {
        if let ast::Item::Use(held) = item
            && let Some(tree) = held.use_tree()
        {
            use_leaves(&tree, "", &mut out);
        }
    }
    out
}

/// Whether every leaf of the `use` line `item` is already imported by `held`,
/// exactly or under a glob of its parent. `None` when `item` is not one `use`.
///
/// A whole-line comparison saw `use a::X;` as missing beside `use a::{X, Y};`
/// and inserted a second import of `X`, which the compiler rejects (E0252).
fn already_imported(held: &BTreeSet<String>, item: &str, edition: Edition) -> Option<bool> {
    let parse = batten_facts::source::rust_parse(item, edition.parser());
    let tree = parse.tree().items().find_map(|top| match top {
        ast::Item::Use(wanted) => wanted.use_tree(),
        _ => None,
    })?;
    let mut wanted = BTreeSet::new();
    use_leaves(&tree, "", &mut wanted);
    Some(wanted.iter().all(|leaf| {
        let path = leaf
            .split_once(" as ")
            .map_or(leaf.as_str(), |(path, _)| path);
        let parent = path.rsplit_once("::").map_or("", |(parent, _)| parent);
        held.contains(leaf) || held.contains(&format!("{parent}::*"))
    }))
}

/// Put `item` (a whole `use …;` line) in scope at the top of the file, once.
///
/// A rename to a trait method needs the trait imported wherever the rename
/// landed. Only TOP-LEVEL `use` items count: one inside an inline module, a
/// comment or a string puts nothing in scope for the file, and is neither a
/// match nor an insertion point. The line goes immediately before the first
/// top-level `use`, or, in a file with none, before its first item, so inner
/// attributes and `//!` docs stay first. A file already importing `item`,
/// compared with whitespace removed, is returned unchanged.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn ensure_use(source: &str, edition: Edition, item: &str) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let file = parse.tree();
    let items: Vec<ast::Item> = file.items().collect();
    if already_imported(&held_leaves(&items), item, edition) == Some(true) {
        return Ok(source.to_owned());
    }
    let anchor = items
        .iter()
        .find(|top| matches!(top, ast::Item::Use(_)))
        .or_else(|| items.first());
    let at = anchor.map_or(source.len(), |top| {
        usize::from(top.syntax().text_range().start())
    });
    let mut edited = source.to_owned();
    edited.insert_str(at, &format!("{item}\n"));
    Ok(edited)
}

/// Rewrite every path written exactly `from` to `to`, keeping every other byte
/// (#1276): an item moved between modules. `use a::b::T as _;` becomes
/// `use c::T as _;` and `a::b::T { x }` becomes `c::T { x }` when `from` is
/// `a::b::T` and `to` is `c::T`; a longer path through it (`a::b::T::new`)
/// moves with it, since its qualifier is that path.
///
/// Only a parsed path node is matched, compared as written with whitespace
/// removed. A different path sharing a prefix (`a::b::Tx`), a comment, a string,
/// a path split across a use group (`use a::b::{T}`) and a path inside a macro's
/// token tree are left alone; the last two are the primitive's remainder, read
/// by the caller.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn rewrite_paths(
    source: &str,
    edition: Edition,
    from: &str,
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let mut ranges: Vec<std::ops::Range<usize>> = root
        .descendants()
        .filter_map(ast::Path::cast)
        .filter(|path| {
            let written: String = path
                .syntax()
                .text()
                .to_string()
                .split_whitespace()
                .collect();
            written == from
        })
        .map(|path| {
            let range = path.syntax().text_range();
            usize::from(range.start())..usize::from(range.end())
        })
        .collect();
    if ranges.is_empty() {
        return Ok(source.to_owned());
    }
    // Spliced from the end, so each range's offsets still hold when it is cut.
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in ranges {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Respell every occurrence of the path `from` (`a::b::c`) as `to`, matched
/// as a SEQUENCE OF TOKENS: a path the parser built and one inside a macro's
/// unparsed arguments alike, whitespace between tokens ignored. A match never
/// starts mid-path (the token before it is not `::`) and never ends mid-path
/// (the token after it is not `::` followed by more of a longer name it would
/// cut short is fine; it only refuses a longer final segment, as `hostname`
/// for `host`). Strings and comments are single tokens and never match.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn rewrite_token_paths(
    source: &str,
    edition: Edition,
    from: &str,
    to: &str,
) -> Result<String, CouldNotLook> {
    rewrite_token_paths_within(source, edition, (from, to), &[])
}

/// [`rewrite_token_paths`], and with `within` non-empty only inside a
/// function of one of those names: a file whose cases split between the ones
/// a rewrite moves and the ones it must keep names the moved ones.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn rewrite_token_paths_within(
    source: &str,
    edition: Edition,
    (from, to): (&str, &str),
    within: &[&str],
) -> Result<String, CouldNotLook> {
    use ra_ap_syntax::SyntaxKind;
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let tokens: Vec<_> = parse
        .syntax_node()
        .descendants_with_tokens()
        .filter_map(ra_ap_syntax::NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia())
        .collect();
    let want: String = from.split_whitespace().collect();
    // A `to` that is `from` plus a suffix (`EnvRead` to `EnvRead<'_>`): a path
    // already followed by the suffix is the rewrite's own output, so a second
    // run leaves it alone instead of appending the suffix again.
    let done_suffix: Option<String> = to
        .split_whitespace()
        .collect::<String>()
        .strip_prefix(want.as_str())
        .filter(|suffix| !suffix.is_empty())
        .map(str::to_owned);
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        // A macro's tokens spell `::` as two `:`; ONE `:` is a field's or a
        // binding's (`cache: crate::a::B`), and the path after it is whole.
        let colon = |back: usize| {
            index
                .checked_sub(back)
                .is_some_and(|at| tokens[at].kind() == ra_ap_syntax::SyntaxKind::COLON)
        };
        let before_is_path = index > 0
            && (tokens[index - 1].kind() == ra_ap_syntax::SyntaxKind::COLON2
                || (colon(1) && colon(2)));
        if before_is_path || !want.starts_with(tokens[index].text()) {
            index += 1;
            continue;
        }
        let mut spelled = String::new();
        let mut end = index;
        while end < tokens.len() && spelled.len() < want.len() {
            spelled.push_str(tokens[end].text());
            end += 1;
        }
        let whole = spelled == want
            && tokens[end - 1].kind() == SyntaxKind::IDENT
            && !(end < tokens.len() && tokens[end].kind() == SyntaxKind::IDENT);
        if whole {
            let start = usize::from(tokens[index].text_range().start());
            let stop = usize::from(tokens[end - 1].text_range().end());
            let already = done_suffix.as_deref().is_some_and(|suffix| {
                let mut after = String::new();
                for token in &tokens[end..] {
                    if after.len() >= suffix.len() {
                        break;
                    }
                    after.push_str(token.text());
                }
                after.starts_with(suffix)
            });
            if !already {
                ranges.push(start..stop);
            }
            index = end;
        } else {
            index += 1;
        }
    }
    if !within.is_empty() {
        let spans: Vec<std::ops::Range<usize>> = parse
            .syntax_node()
            .descendants()
            .filter_map(ast::Fn::cast)
            .filter(|function| {
                ast::HasName::name(function)
                    .is_some_and(|name| within.iter().any(|named| name.text() == *named))
            })
            .map(|function| {
                let range = function.syntax().text_range();
                usize::from(range.start())..usize::from(range.end())
            })
            .collect();
        ranges.retain(|range| {
            spans
                .iter()
                .any(|span| span.start <= range.start && range.end <= span.end)
        });
    }
    if ranges.is_empty() {
        return Ok(source.to_owned());
    }
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in ranges {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Rewrite each spawn of `program` built as `…Command::new("<program>").<method>(X)`
/// into `to(X)`: the head of the chain is replaced and every call after it is
/// kept, so `to` returns a value answering the chain's remaining calls. A
/// `Command::new` of any other program, a `program` in a string elsewhere,
/// and a chain whose first call is not `method` are left alone.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn redirect_spawns(
    source: &str,
    edition: Edition,
    (program, method): (&str, &str),
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let literal = format!("\"{program}\"");
    let mut edits: Vec<(std::ops::Range<usize>, String)> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter(|call| call.name_ref().is_some_and(|name| name.text() == method))
        .filter_map(|call| {
            let ast::Expr::CallExpr(new) = call.receiver()? else {
                return None;
            };
            let callee: String = new
                .expr()?
                .syntax()
                .text()
                .to_string()
                .split_whitespace()
                .collect();
            if !(callee == "Command::new" || callee.ends_with("::Command::new")) {
                return None;
            }
            let mut args = new.arg_list()?.args();
            let only = args.next()?;
            if args.next().is_some() || only.syntax().text() != literal.as_str() {
                return None;
            }
            let arg_list = call.arg_list()?;
            let range = call.syntax().text_range();
            Some((
                usize::from(range.start())..usize::from(range.end()),
                format!("{to}{}", arg_list.syntax().text()),
            ))
        })
        .collect();
    if edits.is_empty() {
        return Ok(source.to_owned());
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Respell each one-argument `…Command::new(ARG)` whose `ARG`, whitespace
/// removed, equals a rule's spelling into that rule's template, `$ARG`
/// replaced by the argument as written. An argument no rule names is left
/// alone: there is no catch-all, so an unclassified program stays visible to
/// the lint that bans the constructor.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn respell_constructors(
    source: &str,
    edition: Edition,
    rules: &[(String, String)],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let squeeze = |text: String| -> String { text.split_whitespace().collect() };
    let mut edits: Vec<(std::ops::Range<usize>, String)> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
        .filter_map(|new| {
            let callee = squeeze(new.expr()?.syntax().text().to_string());
            if !(callee == "Command::new" || callee.ends_with("::Command::new")) {
                return None;
            }
            let mut args = new.arg_list()?.args();
            let only = args.next()?;
            if args.next().is_some() {
                return None;
            }
            let written = only.syntax().text().to_string();
            let key = squeeze(written.clone());
            let (_, template) = rules.iter().find(|(spelling, _)| *spelling == key)?;
            let range = new.syntax().text_range();
            Some((
                usize::from(range.start())..usize::from(range.end()),
                template.replace("$ARG", &written),
            ))
        })
        .collect();
    if edits.is_empty() {
        return Ok(source.to_owned());
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Remove EVERY `#[expect(<lint>, …)]` and `#[cfg_attr(…, expect(<lint>, …))]`,
/// whatever its owner spells: for a lint raised to `forbid`, where any waiver
/// is itself the error (E0453) and the compiler then names each site the
/// waivers hid.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn drop_expects(source: &str, edition: Edition, lint: &str) -> Result<String, CouldNotLook> {
    // A needle no Rust source holds keeps no owner alive.
    drop_expects_without(source, edition, lint, "\0")
}

/// Remove each `#[expect(<lint>, …)]` (and `#[cfg_attr(…, expect(<lint>, …))]`)
/// whose item, statement or expression no longer spells `needle`: the waiver
/// outlived the site it waived, and the compiler would refuse it as
/// unfulfilled. An attribute whose owner still spells `needle` is kept.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn drop_expects_without(
    source: &str,
    edition: Edition,
    lint: &str,
    needle: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut ranges: Vec<std::ops::Range<usize>> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::Attr::cast)
        .filter(|attr| {
            let text: String = attr
                .syntax()
                .text()
                .to_string()
                .split_whitespace()
                .collect();
            text.contains(&format!("expect({lint},")) || text.contains(&format!("expect({lint})"))
        })
        .filter(|attr| {
            let Some(owner) = attr.syntax().parent() else {
                return false;
            };
            // The owner's text without its own attributes: a waiver's reason
            // naming the type must not keep it alive.
            let mut text = owner.text().to_string();
            for other in owner.children().filter_map(ast::Attr::cast) {
                text = text.replacen(&other.syntax().text().to_string(), "", 1);
            }
            !text.contains(needle)
        })
        .map(|attr| {
            let range = attr.syntax().text_range();
            let (start, mut end) = (usize::from(range.start()), usize::from(range.end()));
            // The attribute's own line ending and the indentation after it go
            // with it, so no blank line is left behind.
            let rest = &source[end..];
            let trailing = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            if rest[trailing..].starts_with('\n') {
                end += trailing + 1;
                let after = &source[end..];
                end += after.len() - after.trim_start_matches([' ', '\t']).len();
            }
            start..end
        })
        .collect();
    if ranges.is_empty() {
        return Ok(source.to_owned());
    }
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in ranges {
        edited.replace_range(range, "");
    }
    Ok(edited)
}

/// Remove `lint` from every `#[allow(..)]`, `#![allow(..)]`, `#[expect(..)]`
/// and `#![expect(..)]` list (#1276): for a lint raised to `forbid`, where any
/// waiver is itself the error. The other lints a list names are kept; a list
/// left with nothing but a `reason` loses the whole attribute.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn drop_lint_waivers(
    source: &str,
    edition: Edition,
    lint: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for attr in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::Attr::cast)
    {
        let Some(meta) = attr.meta() else { continue };
        let Some(kind) = meta.path().map(|path| path.syntax().text().to_string()) else {
            continue;
        };
        if kind != "allow" && kind != "expect" {
            continue;
        }
        let text = meta.syntax().text().to_string();
        let (Some(open), Some(close)) = (text.find('('), text.rfind(')')) else {
            continue;
        };
        let entries = split_top_level(&text[open + 1..close]);
        if !entries.iter().any(|entry| entry == lint) {
            continue;
        }
        let kept: Vec<&String> = entries.iter().filter(|entry| *entry != lint).collect();
        let range = attr.syntax().text_range();
        let (start, mut end) = (usize::from(range.start()), usize::from(range.end()));
        if kept.iter().all(|entry| entry.starts_with("reason")) {
            let rest = &source[end..];
            let trailing = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            if rest[trailing..].starts_with('\n') {
                end += trailing + 1;
                let after = &source[end..];
                end += after.len() - after.trim_start_matches([' ', '\t']).len();
            }
            edits.push((start..end, String::new()));
        } else {
            let bang = if attr.excl_token().is_some() { "!" } else { "" };
            let remaining: Vec<&str> = kept.iter().map(|entry| entry.as_str()).collect();
            edits.push((
                start..end,
                format!("#{bang}[{kind}({})]", remaining.join(", ")),
            ));
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// `list` split at its top-level commas, each entry trimmed, empties dropped.
fn split_top_level(list: &str) -> Vec<String> {
    let (mut entries, mut current, mut depth, mut quoted) =
        (Vec::new(), String::new(), 0_i32, false);
    for c in list.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                entries.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    entries.push(current);
    entries
        .into_iter()
        .map(|entry| entry.trim().to_owned())
        .filter(|entry| !entry.is_empty())
        .collect()
}

/// Every call of a macro named in `from` (bare, or under `std::`) respelled
/// by `to` (#1276): `$args` is the call's own arguments, `$,args` is `, `
/// and them, or nothing for an empty call. `println!("x {y}")` under
/// `_ = writeln!(out()$,args)` is `_ = writeln!(out(), "x {y}")`. A string
/// spelling a macro is a token, never a call, and is left alone.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn respell_macro(
    source: &str,
    edition: Edition,
    from: &[&str],
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::MacroCall::cast)
    {
        let Some(path) = call.path().map(|path| path.syntax().text().to_string()) else {
            continue;
        };
        let name = path.strip_prefix("std::").unwrap_or(&path);
        if !from.contains(&name) {
            continue;
        }
        let Some(tree) = call.token_tree() else {
            continue;
        };
        let inner = tree.syntax().text().to_string();
        let args = inner
            .get(1..inner.len().saturating_sub(1))
            .unwrap_or_default()
            .trim()
            .trim_end_matches(',')
            .trim()
            .to_owned();
        let lead = if args.is_empty() {
            String::new()
        } else {
            format!(", {args}")
        };
        let text = to.replace("$,args", &lead).replace("$args", &args);
        let range = call.syntax().text_range();
        edits.push((usize::from(range.start())..usize::from(range.end()), text));
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Respell every IDENTIFIER token spelled `from` as `to`, wherever it sits:
/// a path, a `use` tree, and the token trees of macro arguments the parser
/// leaves unparsed (`assert_eq!(serde_json::from_str(..))`), which
/// [`rewrite_paths`] cannot see. A string, a comment and a longer identifier
/// (`serde_json_ext`) are other tokens and are never touched.
///
/// Meant for a crate root's own name, where every identifier of that spelling
/// IS the crate; a local of the same name would be respelled too.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn rewrite_ident_tokens(
    source: &str,
    edition: Edition,
    from: &str,
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut ranges: Vec<std::ops::Range<usize>> = parse
        .syntax_node()
        .descendants_with_tokens()
        .filter_map(ra_ap_syntax::NodeOrToken::into_token)
        .filter(|token| token.kind() == ra_ap_syntax::SyntaxKind::IDENT && token.text() == from)
        .map(|token| {
            let range = token.text_range();
            usize::from(range.start())..usize::from(range.end())
        })
        .collect();
    if ranges.is_empty() {
        return Ok(source.to_owned());
    }
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for range in ranges {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Put `item` (a whole `use …;` line) in scope in EVERY module that calls
/// `method`, once each: the innermost inline module around each call, or the
/// file itself.
///
/// A file-level import is wrong both ways for a call inside an inline module.
/// Where the module has its own imports and no `use super::*`, the file's import
/// does not reach it; where the only calls sit in `#[cfg(test)] mod tests`, the
/// file's import is unused in the library build and `-D warnings` refuses it.
/// Measured on #1276: one of each in 198 rewritten files. So the import goes
/// where the call is. In each such module the line lands before its first
/// `use`, or before its first item, at that item's indentation; a module already
/// importing `item` (whitespace removed) is left alone.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn import_for_calls(
    source: &str,
    edition: Edition,
    item: &str,
    method: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let file: Vec<ast::Item> = parse.tree().items().collect();
    // Each scope a call sits in, once: an inline module, or the file.
    let mut scopes: Vec<(Option<ast::Module>, Vec<ast::Item>)> = Vec::new();
    let mut seen: Vec<Option<usize>> = Vec::new();
    for call in root
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter(|call| call.name_ref().is_some_and(|name| name.text() == method))
    {
        let module = enclosing_module(call.syntax());
        // A SCOPE'S IDENTITY: the module's item list by where it starts, or
        // the file itself, which no item list can be mistaken for.
        let list = module.as_ref().and_then(ast::Module::item_list);
        let key = list
            .as_ref()
            .map(|list| usize::from(list.syntax().text_range().start()));
        let items = list.map_or_else(|| file.clone(), |list| list.items().collect());
        if !seen.contains(&key) {
            seen.push(key);
            scopes.push((module, items));
        }
    }
    // A SCOPE THIS RUN IMPORTS INTO counts as holding the item for a child
    // that globs it with `use super::*;`, exactly as one already importing it.
    let importing: Vec<Option<usize>> = scopes
        .iter()
        .filter(|(module, _)| !in_scope(module.as_ref(), &file, item, edition, &[]))
        .map(|(module, _)| scope_key(module.as_ref()))
        .collect();
    let mut inserts: Vec<(usize, String)> = Vec::new();
    for (module, items) in scopes {
        if in_scope(module.as_ref(), &file, item, edition, &importing) {
            continue;
        }
        let Some(anchor) = items
            .iter()
            .find(|held| matches!(held, ast::Item::Use(_)))
            .or_else(|| items.first())
        else {
            continue;
        };
        let at = usize::from(anchor.syntax().text_range().start());
        let line_start = source[..at].rfind('\n').map_or(0, |newline| newline + 1);
        let indent: String = source[line_start..at]
            .chars()
            .take_while(|c| c.is_whitespace())
            .collect();
        inserts.push((at, format!("{item}\n{indent}")));
    }
    inserts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut edited = source.to_owned();
    for (at, text) in inserts {
        edited.insert_str(at, &text);
    }
    Ok(edited)
}

/// The innermost inline module (one with a body) around `node`, if any.
fn enclosing_module(node: &ra_ap_syntax::SyntaxNode) -> Option<ast::Module> {
    node.ancestors()
        .filter_map(ast::Module::cast)
        .find(|module| module.item_list().is_some())
}

/// A scope's identity: its module's item list by where it starts, or `None`
/// for the file.
fn scope_key(module: Option<&ast::Module>) -> Option<usize> {
    module
        .and_then(ast::Module::item_list)
        .map(|list| usize::from(list.syntax().text_range().start()))
}

/// Whether `item` is in scope in `module` (the file when `None`): imported
/// there, or brought in by its `use super::*;` from a parent where it is,
/// a parent in `importing` (this run imports into it) counting as one.
///
/// A TRAIT A GLOB ALREADY BRINGS (#1276): `stream-capture` imported
/// `Streamed` into a `mod tests` whose `use super::*;` had it, the import was
/// unused under `-D warnings`, and the recipe re-added it on every run, never
/// settling.
fn in_scope(
    module: Option<&ast::Module>,
    file: &[ast::Item],
    item: &str,
    edition: Edition,
    importing: &[Option<usize>],
) -> bool {
    let Some(module) = module else {
        return already_imported(&held_leaves(file), item, edition) == Some(true);
    };
    let items: Vec<ast::Item> = module
        .item_list()
        .map_or_else(Vec::new, |list| list.items().collect());
    if already_imported(&held_leaves(&items), item, edition) == Some(true) {
        return true;
    }
    let globs_super = items.iter().any(|held| {
        matches!(held, ast::Item::Use(_))
            && held
                .syntax()
                .text()
                .to_string()
                .split_whitespace()
                .collect::<String>()
                .ends_with("usesuper::*;")
    });
    let parent = module
        .syntax()
        .parent()
        .and_then(|parent| enclosing_module(&parent));
    // THE PARENT HOLDS IT already, or receives it in this run.
    globs_super
        && (importing.contains(&scope_key(parent.as_ref()))
            || in_scope(parent.as_ref(), file, item, edition, importing))
}

/// Rewrite each call of `method` by what its receiver chain already called:
/// `rewrite` is handed the chain's method names, nearest the call last, and
/// answers the replacement for the call's own name and arguments, or `None`
/// to leave it. `cmd.arg(x).stdout(p).output()` hands `["arg", "stdout"]`.
///
/// For a migration whose target depends on how the value was BUILT, which a
/// rename cannot see: on #1276 `output`'s defaults applied only to the streams
/// a chain had not set, and the chain is where that is written down. A chain
/// broken by a `let` is not followed; the compiler, or a reading of the
/// remainder, owns those.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn rewrite_calls_by_chain(
    source: &str,
    edition: Edition,
    method: &str,
    rewrite: &dyn Fn(&[String]) -> Option<String>,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
    {
        let Some(name) = call.name_ref().filter(|name| name.text() == method) else {
            continue;
        };
        let mut chain = Vec::new();
        let mut receiver = call.receiver();
        while let Some(ast::Expr::MethodCallExpr(inner)) = receiver {
            if let Some(called) = inner.name_ref() {
                chain.push(called.text().to_string());
            }
            receiver = inner.receiver();
        }
        chain.reverse();
        let Some(replacement) = rewrite(&chain) else {
            continue;
        };
        let start = usize::from(name.syntax().text_range().start());
        let end = usize::from(call.syntax().text_range().end());
        edits.push((start..end, replacement));
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, replacement) in edits {
        edited.replace_range(range, &replacement);
    }
    Ok(edited)
}

/// Collapse each whole call chain rooted at a zero-argument call of `root`
/// and ending at `terminal` into `to`, where every method between them is one
/// of `methods`, each exactly once, and every one of `methods` appears.
/// `$<method>` in `to` is that method's argument text, verbatim. A chain with
/// any other method, a repeated one, or a missing one is left as it stands.
///
/// FOR A CALL MOVED BEHIND ANOTHER DOOR (CLOUD-2904): `batten().current_dir(d)
/// .args(a).streamed_output()` becomes `run_in_output(d, a)`, the spawn gone
/// and its result's type kept, where a rename could reach only one link.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn collapse_chain(
    source: &str,
    edition: Edition,
    (root, methods, terminal): (&str, &[&str], &str),
    to: &str,
) -> Result<String, CouldNotLook> {
    collapse_chain_within(source, edition, (root, methods, terminal), (to, &[]))
}

/// [`collapse_chain`], and with `within` non-empty only inside a function of
/// one of those names: a chain a type's methods spell for themselves and its
/// cases spell for their own fixture collapse differently.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn collapse_chain_within(
    source: &str,
    edition: Edition,
    (root, methods, terminal): (&str, &[&str], &str),
    (to, within): (&str, &[&str]),
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter(|call| call.name_ref().is_some_and(|name| name.text() == terminal))
        .filter(|call| {
            within.is_empty()
                || call
                    .syntax()
                    .ancestors()
                    .filter_map(ast::Fn::cast)
                    .any(|function| {
                        ast::HasName::name(&function)
                            .is_some_and(|name| within.iter().any(|named| name.text() == *named))
                    })
        })
    {
        let mut captured = std::collections::BTreeMap::<String, String>::new();
        let mut receiver = call.receiver();
        let mut whole = true;
        while let Some(ast::Expr::MethodCallExpr(inner)) = receiver.clone() {
            let Some(name) = inner.name_ref().map(|name| name.text().to_string()) else {
                whole = false;
                break;
            };
            let args: Vec<String> = inner.arg_list().map_or_else(Vec::new, |list| {
                list.args().map(|arg| arg.syntax().to_string()).collect()
            });
            if !methods.contains(&name.as_str())
                || args.len() != 1
                || captured.insert(name, args.join(", ")).is_some()
            {
                whole = false;
                break;
            }
            receiver = inner.receiver();
        }
        let rooted = matches!(&receiver, Some(ast::Expr::CallExpr(base))
        if base.arg_list().is_some_and(|list| list.args().next().is_none())
            && base.expr().is_some_and(|callee| {
                let text = callee.syntax().to_string();
                text == root || text.ends_with(&format!("::{root}"))
            }));
        if !whole || !rooted || captured.len() != methods.len() {
            continue;
        }
        let mut replacement = to.to_owned();
        for (method, text) in &captured {
            replacement = replacement.replace(&format!("${method}"), text);
        }
        let range = call.syntax().text_range();
        edits.push((
            usize::from(range.start())..usize::from(range.end()),
            replacement,
        ));
    }
    // NESTED CHAINS COLLAPSE OUTERMOST FIRST, NEVER BOTH: an inner chain inside
    // an outer one's argument would be edited under an already-replaced range.
    edits.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
    let mut kept: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (range, text) in edits {
        if kept.last().is_some_and(|(last, _)| range.start < last.end) {
            continue;
        }
        kept.push((range, text));
    }
    let mut edited = source.to_owned();
    for (range, text) in kept.into_iter().rev() {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Respell the zero-argument `root()` call of every method chain that ends at
/// one of `terminals` and calls only `methods` between them, each any number
/// of times with any arguments, as `to` (CLOUD-3135): the chain's methods and
/// their arguments are kept byte for byte, only its root changes. A chain that
/// calls any other method (`.stdin(..)`, `.spawn()`) is left whole.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn redirect_chain_root(
    source: &str,
    edition: Edition,
    (root, methods, terminals): (&str, &[&str], &[&str]),
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut roots: Vec<std::ops::Range<usize>> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter(|call| {
            call.name_ref()
                .is_some_and(|name| terminals.contains(&name.text().to_string().as_str()))
        })
    {
        let mut receiver = call.receiver();
        let mut allowed = true;
        while let Some(ast::Expr::MethodCallExpr(inner)) = receiver.clone() {
            if !inner
                .name_ref()
                .is_some_and(|name| methods.contains(&name.text().to_string().as_str()))
            {
                allowed = false;
                break;
            }
            receiver = inner.receiver();
        }
        let Some(ast::Expr::CallExpr(base)) = receiver.filter(|_| allowed) else {
            continue;
        };
        // A CHAIN MARKED AS ITS CASE'S PROCESS BOUNDARY STAYS A SPAWN: the
        // `// PROCESS-BOUNDARY: <reason>` comment in the statement holding it,
        // or just above it, says the process is the subject.
        if marked_boundary(call.syntax()) {
            continue;
        }
        let rooted = base
            .arg_list()
            .is_some_and(|list| list.args().next().is_none())
            && base.expr().is_some_and(|callee| {
                let text = callee.syntax().to_string();
                text == root || text.ends_with(&format!("::{root}"))
            });
        if rooted {
            let range = base.syntax().text_range();
            roots.push(usize::from(range.start())..usize::from(range.end()));
        }
    }
    roots.sort_by_key(|range| std::cmp::Reverse(range.start));
    roots.dedup();
    let mut edited = source.to_owned();
    for range in roots {
        edited.replace_range(range, to);
    }
    Ok(edited)
}

/// Fold a spawn that only carries bytes to stdin into one call (CLOUD-2904).
///
/// Within one block, the triple
///
/// ```text
/// let mut <child> = <command>.spawn().expect(..);
/// <child>.stdin…write_all(<input>.as_bytes())…;
/// …<finish>(<child>)…
/// ```
///
/// becomes `<command>.<to>(&<input>)` at the `<finish>(<child>)` call, and the
/// first two statements go. The write may be discarded with `let _ =`, or sit
/// in a block holding nothing but imports and a name for the pipe. Matched
/// only where `<child>` is named nowhere else in the block, so a child read,
/// waited on or killed — a process that IS the subject — is left whole, as is
/// any statement marked `PROCESS-BOUNDARY`.
///
/// The command starts at `<root>()`, or at a function of the same file whose
/// return type's last segment is `door`.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn fold_stdin_pipe(
    source: &str,
    edition: Edition,
    (root, door): (&str, Option<&str>),
    finish: &str,
    to: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let doors = doors_of(&parse.syntax_node(), root, door);
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for list in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::StmtList::cast)
    {
        let statements: Vec<ast::Stmt> = list.statements().collect();
        for (at, statement) in statements.iter().enumerate() {
            let Some((child, command)) = spawned_child(statement) else {
                continue;
            };
            // ONLY A DOOR'S CHILD: a `std::process::Command` handed in as a
            // parameter has no `<to>` method, and folding it does not compile.
            if marked_boundary(statement.syntax())
                || !door_rooted(&command, &doors, &statements[..at])
            {
                continue;
            }
            let Some((write_at, input)) = statements
                .iter()
                .enumerate()
                .skip(at + 1)
                .find_map(|(index, later)| writes_input(later, &child).map(|input| (index, input)))
            else {
                continue;
            };
            let finishes: Vec<ast::CallExpr> = list
                .syntax()
                .descendants()
                .filter_map(ast::CallExpr::cast)
                .filter(|call| finishes_child(call, finish, &child))
                .collect();
            // NAMED NOWHERE ELSE: the binding, the write and the finish are
            // the child's only three mentions, or its process is the subject.
            let mentions = list
                .syntax()
                .descendants_with_tokens()
                .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                .filter(|token| {
                    token.kind() == ra_ap_syntax::SyntaxKind::IDENT && token.text() == child
                })
                .count();
            let [the_finish] = finishes.as_slice() else {
                continue;
            };
            if mentions != 3 {
                continue;
            }
            let argument = if borrowed_text_parameter(list.syntax(), &input) {
                input
            } else if input.contains(|c: char| c.is_whitespace()) {
                format!("&({input})")
            } else {
                format!("&{input}")
            };
            for removed in [statement, &statements[write_at]] {
                edits.push((whole_lines(source, removed.syntax()), String::new()));
            }
            let range = the_finish.syntax().text_range();
            edits.push((
                usize::from(range.start())..usize::from(range.end()),
                format!("{command}.{to}({argument})"),
            ));
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Fold a held child that is only waited on into a run beside its observer
/// (CLOUD-2904, the testing trophy).
///
/// `let mut <v> = <held>(<args>);`, statements `S`, then
/// `let <r> = <v>.wait()…;` with `<v>` named nowhere else in the block,
/// becomes
///
/// ```text
/// let (<v>_ran, (<bindings>)) = <both>(|| <to>(<args>), || { S (<names>) });
/// let <r> = <v>_ran.status;
/// ```
///
/// `<to>` runs what `<held>` spawned to its end on its own thread, so the
/// statements that read the held child's reports run beside it; every name a
/// `let` in `S` binds is returned out of the observer, keeping its `mut`. A
/// child killed, read by id or named again is its process's subject, and is
/// left whole, as is a statement marked `PROCESS-BOUNDARY`.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn fold_held_wait(
    source: &str,
    edition: Edition,
    (held, to): (&str, &str),
    both: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for list in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::StmtList::cast)
    {
        let statements: Vec<ast::Stmt> = list.statements().collect();
        for (at, statement) in statements.iter().enumerate() {
            let Some((child, args)) = held_binding(statement, held) else {
                continue;
            };
            if marked_boundary(statement.syntax()) {
                continue;
            }
            let Some((wait_at, result)) = statements
                .iter()
                .enumerate()
                .skip(at + 1)
                .find_map(|(index, later)| waited_into(later, &child).map(|r| (index, r)))
            else {
                continue;
            };
            // NAMED NOWHERE ELSE: the binding and the wait are its only two
            // mentions, or the child itself is the case's subject.
            let mentions = list
                .syntax()
                .descendants_with_tokens()
                .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                .filter(|token| {
                    token.kind() == ra_ap_syntax::SyntaxKind::IDENT && token.text() == child
                })
                .count();
            if mentions != 2 {
                continue;
            }
            let between = &statements[at + 1..wait_at];
            // ONLY WHAT THE REST OF THE BLOCK READS leaves the observer: a
            // binding used only inside it stays there, never an unused name.
            let read_after: std::collections::BTreeSet<String> = statements[wait_at + 1..]
                .iter()
                .map(|each| each.syntax().clone())
                .chain(list.tail_expr().map(|tail| tail.syntax().clone()))
                .flat_map(|node| {
                    node.descendants_with_tokens()
                        .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                        .filter(|token| token.kind() == ra_ap_syntax::SyntaxKind::IDENT)
                        .map(|token| token.text().to_owned())
                        .collect::<Vec<_>>()
                })
                .collect();
            let (outer, names) = bound_names(between, &read_after);
            let body = between.iter().fold(String::new(), |mut body, each| {
                use std::fmt::Write as _;
                let _ = writeln!(body, "{}", each.syntax().text());
                body
            });
            // NOTHING RETURNED, NOTHING WRITTEN: a bare `()` tail is a lint.
            let names = if names == "()" {
                String::new()
            } else {
                format!("{names}\n")
            };
            let ran = format!("{child}_ran");
            let folded = format!(
                "let ({ran}, {outer}) = {both}(\n|| {to}({args}),\n|| {{\n{body}{names}}},\n);\nlet {result} = {ran}.status;"
            );
            let start = whole_lines(source, statement.syntax()).start;
            let end = whole_lines(source, statements[wait_at].syntax()).end;
            let indent = &source[start..usize::from(statement.syntax().text_range().start())];
            edits.push((start..end, format!("{indent}{folded}\n")));
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// `let mut <name> = <held>(<args>);`: the name and the argument text.
fn held_binding(statement: &ast::Stmt, held: &str) -> Option<(String, String)> {
    let ast::Stmt::LetStmt(binding) = statement else {
        return None;
    };
    let ast::Pat::IdentPat(name) = binding.pat()? else {
        return None;
    };
    let ast::Expr::CallExpr(call) = binding.initializer()? else {
        return None;
    };
    let ast::Expr::PathExpr(callee) = call.expr()? else {
        return None;
    };
    if callee.path()?.segment()?.name_ref()?.text() != held {
        return None;
    }
    let args = call.arg_list()?;
    let text = args.syntax().text().to_string();
    let inner = text.strip_prefix('(')?.strip_suffix(')')?.trim().to_owned();
    Some((name.name()?.text().to_string(), inner))
}

/// `let <pat> = <child>.wait()…;`: the pattern's text.
fn waited_into(statement: &ast::Stmt, child: &str) -> Option<String> {
    let ast::Stmt::LetStmt(binding) = statement else {
        return None;
    };
    let init = binding.initializer()?.syntax().text().to_string();
    init.starts_with(&format!("{child}.wait()"))
        .then(|| binding.pat().map(|pat| pat.syntax().text().to_string()))
        .flatten()
}

/// The names the `let`s among `statements` bind: as an outer pattern, each
/// keeping its `mut`, and as the tuple the observer returns.
fn bound_names(
    statements: &[ast::Stmt],
    read_after: &std::collections::BTreeSet<String>,
) -> (String, String) {
    let pats: Vec<ast::IdentPat> = statements
        .iter()
        .filter_map(|each| match each {
            ast::Stmt::LetStmt(binding) => binding.pat(),
            _ => None,
        })
        .flat_map(|pat| {
            pat.syntax()
                .descendants()
                .filter_map(ast::IdentPat::cast)
                .collect::<Vec<_>>()
        })
        .filter(|pat| {
            pat.name().is_some_and(|name| {
                name.text() != "_" && read_after.contains(&name.text().to_string())
            })
        })
        .collect();
    let outer: Vec<String> = pats
        .iter()
        .map(|pat| pat.syntax().text().to_string())
        .collect();
    let names: Vec<String> = pats
        .iter()
        .filter_map(|pat| pat.name().map(|name| name.text().to_string()))
        .collect();
    match (outer.as_slice(), names.as_slice()) {
        ([], []) => (String::from("()"), String::from("()")),
        ([one], [name]) => (one.clone(), name.clone()),
        _ => (
            format!("({})", outer.join(", ")),
            format!("({})", names.join(", ")),
        ),
    }
}

/// Respell the root of a binding whose value is later spawned (CLOUD-2904).
///
/// `let mut <name> = <root>();` becomes `let mut <name> = <to>();` with `mark`
/// as a comment line above it, wherever the same block calls
/// `<name>….spawn()`: the live child is the case's subject, so its door is the
/// spawned one, and the mark says so where `binary_spawn_count` counts it. A
/// chain spawned where it is built, `<root>()….spawn()`, takes the same two
/// edits. A binding or chain already marked `PROCESS-BOUNDARY`, or never
/// spawned, is left whole.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn redirect_spawned_root(
    source: &str,
    edition: Edition,
    (root, to): (&str, &str),
    mark: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for list in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::StmtList::cast)
    {
        for statement in list.statements() {
            let ast::Stmt::LetStmt(binding) = &statement else {
                continue;
            };
            let (Some(ast::Pat::IdentPat(name)), Some(ast::Expr::CallExpr(call))) =
                (binding.pat(), binding.initializer())
            else {
                continue;
            };
            let Some(name) = name.name().map(|name| name.text().to_string()) else {
                continue;
            };
            let rooted = call
                .arg_list()
                .is_some_and(|list| list.args().next().is_none())
                && call.expr().is_some_and(|callee| {
                    let text = callee.syntax().to_string();
                    text == root || text.ends_with(&format!("::{root}"))
                });
            if !rooted || marked_boundary(statement.syntax()) {
                continue;
            }
            let spawned = list
                .syntax()
                .descendants()
                .filter_map(ast::MethodCallExpr::cast)
                .filter(|spawn| spawn.name_ref().is_some_and(|it| it.text() == "spawn"))
                .any(|spawn| {
                    std::iter::successors(spawn.receiver(), |inner| match inner {
                        ast::Expr::MethodCallExpr(call) => call.receiver(),
                        _ => None,
                    })
                    .any(|inner| inner.syntax().to_string() == name)
                });
            if !spawned {
                continue;
            }
            let Some(callee) = call.expr() else {
                continue;
            };
            let range = callee.syntax().text_range();
            let callee_text = callee.syntax().to_string();
            edits.push((
                usize::from(range.start())..usize::from(range.end()),
                respelled_root(&callee_text, root, to),
            ));
            edits.extend(mark_above(source, statement.syntax(), mark));
        }
    }
    for (callee, statement) in spawned_chains(&parse.syntax_node(), root) {
        let range = callee.syntax().text_range();
        let text = callee.syntax().to_string();
        edits.push((
            usize::from(range.start())..usize::from(range.end()),
            respelled_root(&text, root, to),
        ));
        edits.extend(mark_above(source, &statement, mark));
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut edited = source.to_owned();
    for (range, text) in edits {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// `callee`, a path ending in `root`, as `to`. A PATH `to` REPLACES THE WHOLE
/// CALLEE, so a bare `root()` that a `use` brought in needs no new import; a
/// bare `to` keeps the path.
fn respelled_root(callee: &str, root: &str, to: &str) -> String {
    if to.contains("::") {
        return to.to_owned();
    }
    callee
        .strip_suffix(root)
        .map_or_else(|| to.to_owned(), |prefix| format!("{prefix}{to}"))
}

/// The insertion of `// <mark>` on its own line above `statement`, or `None`
/// where the statement does not start its line.
fn mark_above(
    source: &str,
    statement: &ra_ap_syntax::SyntaxNode,
    mark: &str,
) -> Option<(std::ops::Range<usize>, String)> {
    let start = usize::from(statement.text_range().start());
    let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
    let indent = &source[line_start..start];
    indent
        .trim()
        .is_empty()
        .then(|| (start..start, format!("// {mark}\n{indent}")))
}

/// Every unmarked chain `<root>()….spawn()`: its root's callee, and the
/// statement holding it.
fn spawned_chains(
    file: &ra_ap_syntax::SyntaxNode,
    root: &str,
) -> Vec<(ast::Expr, ra_ap_syntax::SyntaxNode)> {
    file.descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .filter(|call| {
            call.name_ref().is_some_and(|name| name.text() == "spawn")
                && !marked_boundary(call.syntax())
        })
        .filter_map(|spawn| {
            let base = std::iter::successors(spawn.receiver(), |inner| match inner {
                ast::Expr::MethodCallExpr(call) => call.receiver(),
                _ => None,
            })
            .last()?;
            let ast::Expr::CallExpr(call) = base else {
                return None;
            };
            let callee = call.expr()?;
            let rooted = callee.syntax().to_string().rsplit("::").next() == Some(root)
                && call.arg_list()?.args().next().is_none();
            let statement = spawn
                .syntax()
                .ancestors()
                .find(|node| ast::Stmt::can_cast(node.kind()))?;
            rooted.then_some((callee, statement))
        })
        .collect()
}

/// In every function taking a parameter named `param`, each call spelled as
/// one of `here` (whitespace aside: `Path::new(".")`) becomes `param` (task 58):
/// the lap's root passed as a value, never resolved against the process's
/// working directory. A call inside a nested function or closure that takes
/// no `param` of its own is left: it has no such name in scope.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn here_to_param(
    source: &str,
    edition: Edition,
    param: &str,
    here: &[&str],
) -> Result<String, CouldNotLook> {
    // TO A FIXED POINT IN ONE RUN: dropping a `let <param> = <here>;`
    // unshadows the sites after it, which the next pass then converts.
    let mut text = here_to_param_once(source, edition, param, here)?;
    loop {
        let again = here_to_param_once(&text, edition, param, here)?;
        if again == text {
            return Ok(text);
        }
        text = again;
    }
}

/// Move a whole read consumed only by `.lines()` onto a streamed line
/// iterator (S1). The callee becomes `to` (`fsio::stream::lines`), and the
/// `.lines()` becomes the per-line adapter the read's own error handling
/// asks for, so no site loses an error it kept:
///
/// | read's adapter          | the stream's             | per line                 |
/// |-------------------------|--------------------------|--------------------------|
/// | `let Ok(x) = .. else`   | as is                    | `.map_while(Result::ok)` |
/// | `.unwrap()`/`.expect()` | as is                    | `.map(Result::unwrap)`   |
/// | `.unwrap_or_default()`  | `.into_iter().flatten()` | `.map_while(Result::ok)` |
/// | `.ok()?`                | as is                    | `.map_while(Result::ok)` |
///
/// The `.lines()` may be on the read itself or on a binding whose one use
/// it is. Left for review: a bare `?` or a `map_err` (no lossless chain
/// form), a binding used any other way, and lines walked in reverse or
/// gathered whole, which need the whole text.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn stream_lines(
    source: &str,
    edition: Edition,
    (read, to): (&str, &str),
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let want = spelled(read);
    let range = |node: &ra_ap_syntax::SyntaxNode| {
        usize::from(node.text_range().start())..usize::from(node.text_range().end())
    };
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
    {
        let Some(callee) = call.expr() else {
            continue;
        };
        if spelled(&callee.syntax().to_string()) != want {
            continue;
        }
        let text = text_of(&call);
        let Some(adapters) = read_adapters(&call, &text) else {
            continue;
        };
        let let_else = text
            .parent()
            .and_then(ast::LetStmt::cast)
            .is_some_and(|stmt| stmt.let_else().is_some());
        let names: Vec<&str> = adapters.iter().map(|(name, _)| name.as_str()).collect();
        let per_line = match names.as_slice() {
            [] if let_else => "map_while(Result::ok)",
            ["unwrap" | "expect"] => "map(Result::unwrap)",
            ["unwrap_or_default"] | ["ok", "?"] => "map_while(Result::ok)",
            // A bare `?` keeps every error only as a `for` loop's `line?`.
            ["?"] => "?",
            _ => continue,
        };
        let Some(lines) = lines_use(&text) else {
            continue;
        };
        let Some(receiver) = lines.receiver() else {
            continue;
        };
        spans.push((range(callee.syntax()), to.to_owned()));
        for (name, method) in &adapters {
            if name == "unwrap_or_default"
                && let Some(method) = method
                && let (Some(start), Some(end)) = (method.name_ref(), method.arg_list())
            {
                let at = usize::from(start.syntax().text_range().start());
                spans.push((
                    at..range(end.syntax()).end,
                    String::from("into_iter().flatten()"),
                ));
            }
        }
        let suffix = usize::from(receiver.syntax().text_range().end())..range(lines.syntax()).end;
        if per_line == "?" {
            // `for <pat> in text.lines() { .. }` only: the loop iterates the
            // stream, and its body opens with `let <pat> = <pat>?;`.
            let Some((pat, open)) = for_loop_of(&lines) else {
                spans.pop();
                continue;
            };
            spans.push((suffix, String::new()));
            spans.push((open..open, format!(" let {pat} = {pat}?;")));
        } else {
            spans.push((suffix, format!(".{per_line}")));
        }
    }
    spans.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in spans {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Where `lines` is the iterable of a `for` loop with a plain identifier
/// pattern: that pattern, and the offset just past the loop body's `{`.
fn for_loop_of(lines: &ast::MethodCallExpr) -> Option<(String, usize)> {
    let each = ast::ForExpr::cast(lines.syntax().parent()?)?;
    if each.iterable()?.syntax() != lines.syntax() {
        return None;
    }
    let ast::Pat::IdentPat(pat) = each.pat()? else {
        return None;
    };
    let open = ast::HasLoopBody::loop_body(&each)?
        .stmt_list()?
        .l_curly_token()?;
    Some((
        pat.syntax().to_string(),
        usize::from(open.text_range().end()),
    ))
}

/// The adapters between a read `call` and its `text`, innermost first: each a
/// method's name with the method, or `?` with none. `None` where the climb
/// went through anything else (an `or_else` alternative).
fn read_adapters(
    call: &ast::CallExpr,
    text: &ra_ap_syntax::SyntaxNode,
) -> Option<Vec<(String, Option<ast::MethodCallExpr>)>> {
    let mut found = Vec::new();
    let mut at = call.syntax().clone();
    while &at != text {
        let up = at.parent()?;
        if let Some(method) = ast::MethodCallExpr::cast(up.clone()) {
            found.push((method.name_ref()?.text().to_string(), Some(method)));
        } else if ast::TryExpr::can_cast(up.kind()) {
            found.push((String::from("?"), None));
        } else {
            return None;
        }
        at = up;
    }
    Some(found)
}

/// The `.lines()` call `text`'s lines are taken by: on `text` itself, or on a
/// binding whose one use it is. Not one walked in reverse or gathered whole,
/// which need the whole text.
fn lines_use(text: &ra_ap_syntax::SyntaxNode) -> Option<ast::MethodCallExpr> {
    let is_lines = |method: &ast::MethodCallExpr| {
        method.name_ref().is_some_and(|got| got.text() == "lines")
            && method
                .arg_list()
                .is_some_and(|args| args.args().next().is_none())
            && !method
                .syntax()
                .parent()
                .and_then(ast::MethodCallExpr::cast)
                .and_then(|next| next.name_ref())
                .is_some_and(|next| matches!(next.text().to_string().as_str(), "rev" | "collect"))
    };
    let parent = text.parent()?;
    if let Some(method) = ast::MethodCallExpr::cast(parent.clone())
        && method
            .receiver()
            .is_some_and(|receiver| receiver.syntax() == text)
    {
        return is_lines(&method).then_some(method);
    }
    only_use(&ast::LetStmt::cast(parent)?)?
        .syntax()
        .ancestors()
        .find_map(ast::PathExpr::cast)
        .and_then(|path| path.syntax().parent())
        .and_then(ast::MethodCallExpr::cast)
        .filter(is_lines)
}

/// The one use of the binding `stmt` introduces, in its function after it:
/// `None` where it is used twice or more, or named inside a macro's tokens.
fn only_use(stmt: &ast::LetStmt) -> Option<ast::NameRef> {
    let name = stmt
        .pat()?
        .syntax()
        .descendants()
        .find_map(ast::IdentPat::cast)?
        .name()?
        .text()
        .to_string();
    let body = stmt.syntax().ancestors().find_map(ast::Fn::cast)?;
    let after = stmt.syntax().text_range().end();
    let uses: Vec<ast::NameRef> = body
        .syntax()
        .descendants()
        .filter_map(ast::NameRef::cast)
        .filter(|used| used.text() == name.as_str() && used.syntax().text_range().start() >= after)
        .collect();
    let [only] = uses.as_slice() else {
        return None;
    };
    // A MACRO'S ARGUMENTS ARE A TOKEN TREE, never parsed as uses: a binding
    // named inside `format!("{text}")` or `assert!(.., "{text}")` is used
    // again, so it is not single-use.
    let in_macro = body
        .syntax()
        .descendants()
        .filter_map(ast::MacroCall::cast)
        .filter(|mac| mac.syntax().text_range().start() >= after)
        .filter_map(|mac| mac.token_tree())
        .flat_map(|tree| {
            tree.syntax()
                .descendants_with_tokens()
                .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                .collect::<Vec<_>>()
        })
        .any(|token| {
            token.text() == name.as_str()
                || (token.kind() == ra_ap_syntax::SyntaxKind::STRING
                    && token.text().contains(&format!("{{{name}")))
        });
    (!in_macro).then(|| only.clone())
}

/// How [`fold_read`] folds a read into its one consumer.
#[derive(Debug, Clone, Copy)]
pub struct Fold<'a> {
    /// The eager read, as spelled.
    pub read: &'a str,
    /// The function the read's text is passed to by reference, as spelled.
    pub consumer: &'a str,
    /// The streamed read that answers what `consumer` did, as spelled: it
    /// returns `io::Result<T>` where `consumer` returned `T`.
    pub to: &'a str,
    /// The binding's new name, which now holds `T`.
    pub bind: &'a str,
    /// Whether `consumer` over empty text equals `T`'s default, so a read
    /// that fell back to an empty text (`.unwrap_or_default()`) folds too.
    pub empty_is_default: bool,
}

/// Fold a whole read whose one use is `consumer(&text)` into a streamed
/// read `to` that answers the same (S1): `let text = read(p)<adapters>;` with
/// that one use becomes `let <bind> = to(p)<adapters>;` with the use
/// `<bind>`. The adapters (`?`, `.ok()?`, `let .. else`, `.context(..)`)
/// are kept, since `to` errs where the read did. `.unwrap_or_default()` folds
/// only where [`Fold::empty_is_default`] says the consumer agrees. Any other
/// use of the text needs it whole and is left.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn fold_read(source: &str, edition: Edition, fold: Fold<'_>) -> Result<String, CouldNotLook> {
    let Fold {
        read,
        consumer,
        to,
        bind,
        empty_is_default,
    } = fold;
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let (want, consumer) = (spelled(read), spelled(consumer));
    let range = |node: &ra_ap_syntax::SyntaxNode| {
        usize::from(node.text_range().start())..usize::from(node.text_range().end())
    };
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
    {
        let Some(callee) = call.expr() else {
            continue;
        };
        if spelled(&callee.syntax().to_string()) != want {
            continue;
        }
        // THE READ'S TEXT IS A `let`'S WHOLE INITIALIZER, through its adapters.
        let text = text_of(&call);
        let Some(stmt) = text.parent().and_then(ast::LetStmt::cast) else {
            continue;
        };
        if stmt.initializer().is_none_or(|init| init.syntax() != &text) {
            continue;
        }
        let Some(adapters) = read_adapters(&call, &text) else {
            continue;
        };
        // A FALLBACK IS A SECOND READ the fold would leave as text, and a
        // defaulted read folds only where the consumer says empty is default.
        if adapters.iter().any(|(name, _)| {
            matches!(name.as_str(), "or_else" | "unwrap_or_else")
                || (name == "unwrap_or_default" && !empty_is_default)
        }) {
            continue;
        }
        let Some(name) = stmt
            .pat()
            .and_then(|pat| pat.syntax().descendants().find_map(ast::IdentPat::cast))
            .and_then(|pat| pat.name())
        else {
            continue;
        };
        let Some(used) = only_use(&stmt) else {
            continue;
        };
        // THE USE IS `consumer(&text)`, exactly: the borrow is the one argument.
        let Some(call_site) = used
            .syntax()
            .ancestors()
            .find_map(ast::RefExpr::cast)
            .and_then(|borrow| borrow.syntax().parent())
            .and_then(|args| args.parent())
            .and_then(ast::CallExpr::cast)
            .filter(|call_site| {
                call_site
                    .arg_list()
                    .is_some_and(|args| args.args().count() == 1)
                    && call_site
                        .expr()
                        .is_some_and(|callee| spelled(&callee.syntax().to_string()) == consumer)
            })
        else {
            continue;
        };
        spans.push((range(callee.syntax()), to.to_owned()));
        spans.push((range(name.syntax()), bind.to_owned()));
        spans.push((range(call_site.syntax()), bind.to_owned()));
    }
    spans.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in spans {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Fold the parameters `first` and `second` of the free function `function`
/// into one tuple parameter, `(first, second): (A, B)` in `first`'s place, and
/// wrap the matching arguments at every bare call in `source` the same way:
/// a function over clippy's argument limit once a value is threaded into it.
/// A definition already taking the pair, or lacking either name, is left, and
/// so are its calls.
///
/// A file holding no definition of `function` pairs nothing unless `at` names
/// the pair's positions: then each call that `function` names (qualified, as
/// `land::verify`) and that passes more than both positions has its arguments
/// at `at` folded, the same as a call beside the definition. A call whose
/// argument at the first position is already a tuple is left, so a second run
/// rewrites nothing.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn pair_arguments(
    source: &str,
    edition: Edition,
    function: &str,
    (first, second): (&str, &str),
    at: Option<(usize, usize)>,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let Some(params) = root
        .descendants()
        .filter_map(ast::Fn::cast)
        .find(|one| ast::HasName::name(one).is_some_and(|name| name.text() == function))
        .and_then(|one| one.param_list())
    else {
        return Ok(at.map_or_else(
            || source.to_owned(),
            |at| paired_calls(source, &root, function, at),
        ));
    };
    let listed: Vec<ast::Param> = params.params().collect();
    let named = |name: &str| {
        listed.iter().position(|one| {
            one.pat()
                .is_some_and(|pat| spelled(&pat.syntax().to_string()) == name)
        })
    };
    let (Some(at), Some(other)) = (named(first), named(second)) else {
        return Ok(source.to_owned());
    };
    let typed = |one: &ast::Param| {
        one.ty()
            .map_or_else(String::new, |ty| ty.syntax().to_string())
    };
    // (range, replacement); a removed item takes the `, ` before it.
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let removed = |node: &ra_ap_syntax::SyntaxNode, before: &ra_ap_syntax::SyntaxNode| {
        usize::from(before.text_range().end())..usize::from(node.text_range().end())
    };
    let range = |node: &ra_ap_syntax::SyntaxNode| {
        usize::from(node.text_range().start())..usize::from(node.text_range().end())
    };
    let (keep, drop) = (&listed[at], &listed[other]);
    spans.push((
        range(keep.syntax()),
        format!("({first}, {second}): ({}, {})", typed(keep), typed(drop)),
    ));
    if other > 0 {
        spans.push((
            removed(drop.syntax(), listed[other - 1].syntax()),
            String::new(),
        ));
    }
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        if !callee
            .path()
            .is_some_and(|path| names_function(&path, function))
        {
            continue;
        }
        let Some(args) = call.arg_list() else {
            continue;
        };
        let passed: Vec<ast::Expr> = args.args().collect();
        if passed.len() != listed.len() || other == 0 {
            continue;
        }
        spans.push((
            range(passed[at].syntax()),
            format!("({}, {})", passed[at].syntax(), passed[other].syntax()),
        ));
        spans.push((
            removed(passed[other].syntax(), passed[other - 1].syntax()),
            String::new(),
        ));
    }
    spans.extend(macro_pairs(
        &root,
        function,
        (at, other),
        Some(listed.len()),
    ));
    spans.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in spans {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// Join the parameter `first` of the free function `function` into the
/// tuple parameter right after it: `first: F, (a, b): (A, B)` becomes
/// `(first, a, b): (F, A, B)`, and every call naming `function` whose
/// argument in `first`'s place is no tuple while the next one is a tuple
/// literal has the two joined, `f(x, (y, z))` becoming `f((x, y, z))`. A
/// value threaded beside one a function already takes paired, past clippy's
/// argument limit.
///
/// The position is the definition's; a file holding none joins its calls
/// only when `at` names it. A definition whose next parameter is not a tuple
/// pattern of a tuple type is left, and so are its calls. A second run
/// rewrites nothing: the parameter is gone, and each joined call's argument
/// in its place is now a tuple. A call inside a macro's tokens joins the same
/// ([`macro_joins`]), as [`pair_arguments`] and [`add_leading_argument`] rewrite
/// there too; a call passing a tuple held in a binding (`f(x, pair)`) is left:
/// the compiler names it.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source`.
pub fn join_tuple_argument(
    source: &str,
    edition: Edition,
    function: &str,
    first: &str,
    at: Option<usize>,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let root = parse.syntax_node();
    let range = |node: &ra_ap_syntax::SyntaxNode| {
        usize::from(node.text_range().start())..usize::from(node.text_range().end())
    };
    // The text inside a tuple's parentheses, its own trailing comma dropped.
    let inside = |node: &ra_ap_syntax::SyntaxNode| -> Option<String> {
        let text = node.to_string();
        let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
        Some(inner.trim().trim_end_matches(',').trim().to_owned())
    };
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let definition = root
        .descendants()
        .filter_map(ast::Fn::cast)
        .find(|one| ast::HasName::name(one).is_some_and(|name| name.text() == function))
        .and_then(|one| one.param_list());
    let position = match definition {
        Some(params) => {
            let listed: Vec<ast::Param> = params.params().collect();
            let Some(place) = listed.iter().position(|one| {
                one.pat()
                    .is_some_and(|pat| spelled(&pat.syntax().to_string()) == first)
            }) else {
                return Ok(source.to_owned());
            };
            let Some(next) = listed.get(place + 1) else {
                return Ok(source.to_owned());
            };
            let (Some(ast::Pat::TuplePat(pats)), Some(ast::Type::TupleType(types))) =
                (next.pat(), next.ty())
            else {
                return Ok(source.to_owned());
            };
            let (Some(pats), Some(types)) = (inside(pats.syntax()), inside(types.syntax())) else {
                return Ok(source.to_owned());
            };
            let leading = listed[place]
                .ty()
                .map_or_else(String::new, |ty| ty.syntax().to_string());
            spans.push((
                usize::from(listed[place].syntax().text_range().start())
                    ..usize::from(next.syntax().text_range().end()),
                format!("({first}, {pats}): ({leading}, {types})"),
            ));
            place
        }
        None => match at {
            Some(place) => place,
            None => return Ok(source.to_owned()),
        },
    };
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        if !callee
            .path()
            .is_some_and(|path| names_function(&path, function))
        {
            continue;
        }
        let Some(args) = call.arg_list() else {
            continue;
        };
        let passed: Vec<ast::Expr> = args.args().collect();
        let (Some(lead), Some(ast::Expr::TupleExpr(tuple))) =
            (passed.get(position), passed.get(position + 1))
        else {
            continue;
        };
        if matches!(lead, ast::Expr::TupleExpr(_)) {
            continue;
        }
        let Some(rest) = inside(tuple.syntax()) else {
            continue;
        };
        spans.push((
            usize::from(lead.syntax().text_range().start())..range(tuple.syntax()).end,
            format!("({}, {rest})", lead.syntax()),
        ));
    }
    spans.extend(macro_joins(&root, function, position));
    spans.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in spans {
        edited.replace_range(range, &text);
    }
    Ok(edited)
}

/// The joins for calls `function(..)` inside a macro's token tree
/// (`assert!(f(x, (y, z)))`), which the parser leaves as tokens, the same as
/// [`join_tuple_argument`] makes for a parsed call: the argument at `at`,
/// where it is no tuple and the next one is a parenthesised list with a comma,
/// joins that list, `(x, y, z)`. A call's arguments are its tree's top-level
/// items split at commas, as [`macro_pairs`] splits them, so a nested call's
/// commas never split; a method, and a call preceded by `::` it does not name,
/// are left.
fn macro_joins(
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
    at: usize,
) -> Vec<(std::ops::Range<usize>, String)> {
    use ra_ap_syntax::{SyntaxElement, SyntaxKind};
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    let span = |group: &[SyntaxElement]| -> Option<std::ops::Range<usize>> {
        Some(
            usize::from(group.first()?.text_range().start())
                ..usize::from(group.last()?.text_range().end()),
        )
    };
    // A parenthesised list holding a comma: a tuple, as tokens.
    let tuple = |group: &[SyntaxElement]| -> Option<ra_ap_syntax::SyntaxNode> {
        match group {
            [SyntaxElement::Node(one)]
                if one.first_token().map(|open| open.kind()) == Some(SyntaxKind::L_PAREN)
                    && one
                        .children_with_tokens()
                        .any(|item| item.kind() == SyntaxKind::COMMA) =>
            {
                Some(one.clone())
            }
            _ => None,
        }
    };
    let mut spans = Vec::new();
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for found in 0..items.len() {
            let Some(start) = path_start(&items, found, function) else {
                continue;
            };
            let bare = bare_in_tokens(&items, start);
            let Some(args) = items.get(found + 1).and_then(|next| next.as_node()) else {
                continue;
            };
            if !bare
                || args.first_token().map(|open| open.kind()) != Some(SyntaxKind::L_PAREN)
                || shadowed(&tree, function)
            {
                continue;
            }
            let inner: Vec<SyntaxElement> = args
                .children_with_tokens()
                .filter(|item| !trivia(item.kind()))
                .collect();
            let inner = inner.get(1..inner.len().saturating_sub(1)).unwrap_or(&[]);
            let groups: Vec<&[SyntaxElement]> = inner
                .split(|item| item.kind() == SyntaxKind::COMMA)
                .filter(|group| !group.is_empty())
                .collect();
            let (Some(lead), Some(next)) = (groups.get(at), groups.get(at + 1)) else {
                continue;
            };
            let Some(list) = tuple(next) else {
                continue;
            };
            if tuple(lead).is_some() {
                continue;
            }
            let (Some(lead_span), Some(next_span)) = (span(lead), span(next)) else {
                continue;
            };
            let offset = usize::from(tree.text_range().start());
            let whole = tree.text().to_string();
            let lead_text = &whole[lead_span.start - offset..lead_span.end - offset];
            let text = list.text().to_string();
            let Some(rest) = text
                .trim()
                .strip_prefix('(')
                .and_then(|text| text.strip_suffix(')'))
            else {
                continue;
            };
            let rest = rest.trim().trim_end_matches(',').trim();
            spans.push((
                lead_span.start..next_span.end,
                format!("({lead_text}, {rest})"),
            ));
        }
    }
    spans
}

/// The folds for bare calls `function(..)` inside a macro's token tree
/// (`vec![f(a, b)]`), which the parser leaves as tokens, the same as
/// [`pair_arguments`] makes for a parsed call: the argument at `at` becomes
/// `(at, other)` and `other` goes. A call's arguments are its tree's
/// top-level items split at commas; a nested call is one child tree, so its
/// commas never split. `arity`, where a definition gives it, is the count a
/// call must pass; without it the call must pass more than `other` and its
/// argument at `at` must not already be a tuple.
fn macro_pairs(
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
    (at, other): (usize, usize),
    arity: Option<usize>,
) -> Vec<(std::ops::Range<usize>, String)> {
    use ra_ap_syntax::{SyntaxElement, SyntaxKind};
    let trivia = |kind: SyntaxKind| matches!(kind, SyntaxKind::WHITESPACE | SyntaxKind::COMMENT);
    let span = |group: &[SyntaxElement]| -> Option<std::ops::Range<usize>> {
        Some(
            usize::from(group.first()?.text_range().start())
                ..usize::from(group.last()?.text_range().end()),
        )
    };
    let mut spans = Vec::new();
    if other == 0 || at >= other {
        return spans;
    }
    for tree in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE)
    {
        let items: Vec<_> = tree
            .children_with_tokens()
            .filter(|item| !trivia(item.kind()))
            .collect();
        for found in 0..items.len() {
            let Some(start) = path_start(&items, found, function) else {
                continue;
            };
            let bare = bare_in_tokens(&items, start);
            let Some(args) = items.get(found + 1).and_then(|next| next.as_node()) else {
                continue;
            };
            if !bare
                || args.first_token().map(|open| open.kind()) != Some(SyntaxKind::L_PAREN)
                || shadowed(&tree, function)
            {
                continue;
            }
            let inner: Vec<SyntaxElement> = args
                .children_with_tokens()
                .filter(|item| !trivia(item.kind()))
                .collect();
            let inner = inner.get(1..inner.len().saturating_sub(1)).unwrap_or(&[]);
            let groups: Vec<&[SyntaxElement]> = inner
                .split(|item| item.kind() == SyntaxKind::COMMA)
                .filter(|group| !group.is_empty())
                .collect();
            let tuple = groups.get(at).is_some_and(|group| {
                matches!(group, [SyntaxElement::Node(one)]
                    if one.first_token().map(|open| open.kind()) == Some(SyntaxKind::L_PAREN)
                        && one.children_with_tokens().any(|item| item.kind() == SyntaxKind::COMMA))
            });
            let counted = arity.map_or(groups.len() > other && !tuple, |want| groups.len() == want);
            if !counted {
                continue;
            }
            let (Some(kept), Some(gone), Some(before)) = (
                span(groups[at]),
                span(groups[other]),
                span(groups[other - 1]),
            ) else {
                continue;
            };
            let text = |range: &std::ops::Range<usize>| -> String {
                let offset = usize::from(tree.text_range().start());
                tree.text().to_string()[range.start - offset..range.end - offset].to_owned()
            };
            spans.push((kept.clone(), format!("({}, {})", text(&kept), text(&gone))));
            spans.push((before.end..gone.end, String::new()));
        }
    }
    spans
}

/// Where the path `function` (`batten::land::verify`, or a bare `verify`) that
/// ends at token `at` of a macro's token tree `items` starts, when it does:
/// its segments read back from the last, each `::` spelled as one `::` token
/// or as two `:` (a token tree's lexing).
fn path_start(items: &[ra_ap_syntax::SyntaxElement], at: usize, function: &str) -> Option<usize> {
    use ra_ap_syntax::SyntaxKind;
    let mut index = at;
    let segments: Vec<&str> = function.split("::").collect();
    for (nth, segment) in segments.iter().rev().enumerate() {
        let token = items.get(index)?.as_token()?;
        // `crate`, `super` and `self` lex as keywords, never identifiers: a
        // path led by one (`crate::rest::f`) is still this path (AU19).
        let named = matches!(
            token.kind(),
            SyntaxKind::IDENT | SyntaxKind::CRATE_KW | SyntaxKind::SUPER_KW | SyntaxKind::SELF_KW
        );
        if !named || token.text() != *segment {
            return None;
        }
        if nth + 1 == segments.len() {
            break;
        }
        let before = index.checked_sub(1)?;
        index = match items.get(before)?.kind() {
            SyntaxKind::COLON2 => before.checked_sub(1)?,
            SyntaxKind::COLON if items.get(before.checked_sub(1)?)?.kind() == SyntaxKind::COLON => {
                before.checked_sub(2)?
            }
            _ => return None,
        };
    }
    Some(index)
}

/// Whether a bare call to `function` at `call` names a local instead: a
/// binding of `function` IN SCOPE AT THE CALL (a test's
/// `let sweep = |..| ..; sweep(..)`, or a parameter of the enclosing
/// function), which is no call of the function. A qualified name is never a
/// local. A binding the call cannot see is no shadow: a `let`'s own name in
/// its initializer (`let headers = headers(..)`), or another closure's
/// parameter (`let json = |wire: &Wire| ..; wire(..)`), CLOUD-2904.
fn shadowed(call: &ra_ap_syntax::SyntaxNode, function: &str) -> bool {
    !function.contains("::")
        && (call
            .ancestors()
            .find_map(ast::Fn::cast)
            .is_some_and(|enclosing| {
                enclosing
                    .param_list()
                    .is_some_and(|params| binds_name(params.syntax(), function))
                    || bound_at(call, &enclosing, function)
            })
            || in_a_module_defining(call, function))
}

/// Whether `node` sits in an inline module that defines its own free
/// function `name` while the file defines one at its top level: there a bare
/// `name` is the module's item, another function (`lease.rs`'s
/// `mod local { fn swap }` beside the forge's `swap`, CLOUD-2904).
fn in_a_module_defining(node: &ra_ap_syntax::SyntaxNode, name: &str) -> bool {
    let Some(file) = node.ancestors().find_map(ast::SourceFile::cast) else {
        return false;
    };
    defines_free(file.items(), name)
        && node
            .ancestors()
            .find_map(ast::Module::cast)
            .and_then(|module| module.item_list())
            .is_some_and(|list| defines_free(list.items(), name))
}

/// Whether `items` hold a free function (no `self`) named `name`.
fn defines_free(mut items: impl Iterator<Item = ast::Item>, name: &str) -> bool {
    items.any(|item| match item {
        ast::Item::Fn(one) => {
            ast::HasName::name(&one).is_some_and(|got| got.text() == name)
                && one
                    .param_list()
                    .is_none_or(|params| params.self_param().is_none())
        }
        _ => false,
    })
}

/// Whether `node` binds `name` itself: an identifier pattern in it, not one
/// inside a nested block or closure (those scopes end before any site after).
fn binds_name(node: &ra_ap_syntax::SyntaxNode, name: &str) -> bool {
    node.descendants()
        .filter_map(ast::IdentPat::cast)
        .filter(|bound| ast::HasName::name(bound).is_some_and(|bound| bound.text() == name))
        .any(|bound| {
            !bound
                .syntax()
                .ancestors()
                .take_while(|up| up != node)
                .any(|up| {
                    ast::BlockExpr::can_cast(up.kind()) || ast::ClosureExpr::can_cast(up.kind())
                })
        })
}

/// Whether a rebinding of `name` is IN SCOPE AT `site` inside `owner`: an
/// earlier `let` in an enclosing block, or the pattern of an enclosing
/// closure, match arm, `for`, `if let` or `while let`. A rebinding the site
/// cannot see (a later `let`, another closure's parameter) is no shadow, and
/// `owner`'s own parameters are not looked at.
fn bound_at(site: &ra_ap_syntax::SyntaxNode, owner: &ast::Fn, name: &str) -> bool {
    let start = site.text_range().start();
    site.ancestors()
        .take_while(|up| up != owner.syntax())
        .any(|up| {
            // A `let`'s own pattern is not in scope in its initializer, nor
            // an `if let`'s or `while let`'s in its scrutinee (ring CL2,
            // 26 Dec): only the body, and a later condition in a let-chain,
            // see that binding.
            if ast::LetStmt::can_cast(up.kind()) || ast::LetExpr::can_cast(up.kind()) {
                return false;
            }
            let in_block = ast::StmtList::can_cast(up.kind());
            up.children()
                .filter(|child| child.text_range().end() <= start)
                .any(|child| match ast::LetStmt::cast(child.clone()) {
                    Some(stmt) => stmt.pat().is_some_and(|pat| binds_name(pat.syntax(), name)),
                    None => !in_block && binds_name(&child, name),
                })
        })
}

/// Whether a call's first argument `first` already passes [`add_leading_argument`]'s
/// value: spelled as `passed`, as `param`'s own name, or as a tuple leading
/// with either, which is where [`pair_arguments`] folds it.
/// Whether two spellings name the same expression up to a path's leading
/// segments: `&config::ParseCache::off()` and `&crate::config::ParseCache::off()`
/// are one argument, spelled from two places (20 Dec).
fn same_path(spelt: &str, wanted: &str) -> bool {
    let (spelt_borrow, spelt) = spelt
        .strip_prefix('&')
        .map_or((false, spelt), |rest| (true, rest));
    let (wanted_borrow, wanted) = wanted
        .strip_prefix('&')
        .map_or((false, wanted), |rest| (true, rest));
    spelt_borrow == wanted_borrow
        && (spelt == wanted
            || spelt.ends_with(&format!("::{wanted}"))
            || wanted.ends_with(&format!("::{spelt}")))
}

fn leads_with(first: &ast::Expr, passed: &str, param: &str) -> bool {
    let named = param.split(':').next().unwrap_or(param).trim();
    // The argument, the parameter's own name, or a borrow of a binding of that
    // name: a case passing its own double (`&files`) already has it.
    let borrowed = format!("&{named}");
    // OR A FIELD OF THAT NAME (21 Dec): `self.cache`, `input.cache` and
    // `&run.cache` hand on the value a struct carries for the run, so a second
    // run must not add the bare name in front of it.
    let field = format!(".{named}");
    let threaded = |expr: &ast::Expr| {
        let spelt = spelled(&expr.syntax().to_string());
        same_path(&spelt, &spelled(passed))
            || spelt == named
            || spelt == borrowed
            || spelt.trim_start_matches('&').ends_with(&field)
    };
    threaded(first)
        || matches!(first, ast::Expr::TupleExpr(tuple)
            if tuple.fields().next().is_some_and(|lead| threaded(&lead)))
}

/// [`pair_arguments`] over a file holding no definition: each call `function`
/// names with more than both positions `at`, and no tuple already at the
/// first, has those two arguments folded into one tuple at the first.
fn paired_calls(
    source: &str,
    root: &ra_ap_syntax::SyntaxNode,
    function: &str,
    (at, other): (usize, usize),
) -> String {
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for call in root.descendants().filter_map(ast::CallExpr::cast) {
        let Some(ast::Expr::PathExpr(callee)) = call.expr() else {
            continue;
        };
        if !callee
            .path()
            .is_some_and(|path| names_function(&path, function))
        {
            continue;
        }
        let Some(args) = call.arg_list() else {
            continue;
        };
        let passed: Vec<ast::Expr> = args.args().collect();
        if other == 0
            || at >= other
            || passed.len() <= other
            || matches!(passed[at], ast::Expr::TupleExpr(_))
        {
            continue;
        }
        let range = |node: &ra_ap_syntax::SyntaxNode| {
            usize::from(node.text_range().start())..usize::from(node.text_range().end())
        };
        spans.push((
            range(passed[at].syntax()),
            format!("({}, {})", passed[at].syntax(), passed[other].syntax()),
        ));
        spans.push((
            usize::from(passed[other - 1].syntax().text_range().end())
                ..usize::from(passed[other].syntax().text_range().end()),
            String::new(),
        ));
    }
    spans.extend(macro_pairs(root, function, (at, other), None));
    spans.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in spans {
        edited.replace_range(range, &text);
    }
    edited
}

/// One pass of [`here_to_param`].
/// Whether `param` (`name: Type`) is declared a shared reference.
fn shared_ref(param: &str) -> bool {
    param
        .split_once(':')
        .is_some_and(|(_, ty)| ty.trim_start().starts_with('&') && !ty.contains("mut"))
}

/// The range a matched `call` is replaced over. A SHARED BORROW OF THE SITE
/// GOES WITH IT where the parameter is itself a reference (18 Dec):
/// `&state()` under `run: &State` became `&run`, a `&&State` clippy refuses as
/// a needless borrow at every site. `&mut` is kept: it asks for something else.
fn site_range(call: &ast::CallExpr, declared_is_ref: bool) -> std::ops::Range<usize> {
    let borrow = call
        .syntax()
        .parent()
        .and_then(ast::RefExpr::cast)
        .filter(|by| declared_is_ref && by.mut_token().is_none() && by.raw_token().is_none());
    let range = borrow.map_or_else(|| call.syntax().text_range(), |by| by.syntax().text_range());
    usize::from(range.start())..usize::from(range.end())
}

/// Each plain shared borrow `&<param>` under `root` that `sees` (its function
/// takes the parameter, with no rebinding in scope), as the range to replace.
/// Where the parameter is a reference, `&run` under `run: &State` is the
/// needless borrow an earlier run of [`here_to_param`] wrote, so a recipe
/// converges over its own older output.
fn borrows_of(
    root: &ra_ap_syntax::SyntaxNode,
    (param, is_ref): (&str, bool),
    sees: &dyn Fn(&ra_ap_syntax::SyntaxNode) -> bool,
) -> Vec<std::ops::Range<usize>> {
    if !is_ref {
        return Vec::new();
    }
    root.descendants()
        .filter_map(ast::RefExpr::cast)
        .filter(|by| by.mut_token().is_none() && by.raw_token().is_none())
        .filter(|by| {
            by.expr()
                .is_some_and(|inner| spelled(&inner.syntax().to_string()) == param)
        })
        .filter(|by| sees(by.syntax()))
        .map(|by| {
            let range = by.syntax().text_range();
            usize::from(range.start())..usize::from(range.end())
        })
        .collect()
}

fn here_to_param_once(
    source: &str,
    edition: Edition,
    param: &str,
    here: &[&str],
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let wanted: Vec<String> = here.iter().map(|text| spelled(text)).collect();
    // `param` is the parameter as written, `root: &Path`: the name AND the
    // type must match, so a `root: &WorktreeRoot` is never handed a path.
    let declared = spelled(param);
    let declared_is_ref = shared_ref(param);
    let param = param.split(':').next().unwrap_or(param).trim();
    let takes = |function: &ast::Fn| {
        function.param_list().is_some_and(|params| {
            params
                .params()
                .any(|one| spelled(&one.syntax().to_string()) == declared)
        })
    };
    // The site's nearest enclosing function takes `param`, and no rebinding
    // of it is in scope there.
    let sees = |site: &ra_ap_syntax::SyntaxNode| {
        site.ancestors()
            .find_map(ast::Fn::cast)
            .is_some_and(|owner| takes(&owner) && !bound_at(site, &owner, param))
    };
    let mut edits: Vec<std::ops::Range<usize>> = Vec::new();
    for call in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
    {
        if !wanted.contains(&spelled(&call.syntax().to_string())) {
            continue;
        }
        // THE NEAREST ENCLOSING FUNCTION OR CLOSURE DECIDES: a closure with
        // parameters of its own may shadow nothing, so it is looked through;
        // the first function up the tree must take `param`.
        if sees(call.syntax()) {
            edits.push(site_range(&call, declared_is_ref));
        }
    }
    edits.extend(borrows_of(
        &parse.syntax_node(),
        (param, declared_is_ref),
        &sees,
    ));
    // A `let <param> = <here>;` becomes `let <param> = <param>;`, a rebinding
    // that says nothing: the statement goes, with its line, whether this run
    // or an earlier one wrote it.
    let mut drops: Vec<std::ops::Range<usize>> = Vec::new();
    for stmt in parse
        .syntax_node()
        .descendants()
        .filter_map(ast::LetStmt::cast)
    {
        let named = stmt
            .pat()
            .is_some_and(|pat| spelled(&pat.syntax().to_string()) == param);
        let init = stmt
            .initializer()
            .map(|init| spelled(&init.syntax().to_string()));
        let rebinds = init.as_deref() == Some(param)
            || init.as_ref().is_some_and(|init| wanted.contains(init))
                && stmt.initializer().is_some_and(|init| {
                    ast::CallExpr::can_cast(init.syntax().kind()) && sees(init.syntax())
                });
        if named && rebinds && stmt.let_else().is_none() {
            drops.push(statement_span(source, stmt.syntax()));
        }
    }
    Ok(splice(source, edits, drops, param))
}

/// The span removing `node` takes from `source`: its whole line where it
/// stands alone on one, else the node itself.
fn statement_span(source: &str, node: &ra_ap_syntax::SyntaxNode) -> std::ops::Range<usize> {
    let range = node.text_range();
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
    if source[line_start..start].trim().is_empty() && source[end..].starts_with('\n') {
        line_start..end + 1
    } else {
        start..end
    }
}

/// `source` with each of `edits` replaced by `with` and each of `drops`
/// removed; an edit inside a drop goes with it. Spliced from the end, so each
/// offset still holds when it is used.
fn splice(
    source: &str,
    edits: Vec<std::ops::Range<usize>>,
    drops: Vec<std::ops::Range<usize>>,
    with: &str,
) -> String {
    let mut spans: Vec<(std::ops::Range<usize>, &str)> = edits
        .into_iter()
        .filter(|edit| {
            !drops
                .iter()
                .any(|drop| drop.start <= edit.start && edit.end <= drop.end)
        })
        .map(|edit| (edit, with))
        .collect();
    spans.extend(drops.into_iter().map(|drop| (drop, "")));
    spans.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, text) in spans {
        edited.replace_range(range, text);
    }
    edited
}

/// Put `// <mark>` above every statement that calls `call` (by its last path
/// segment), unless the statement already carries a `PROCESS-BOUNDARY` mark.
///
/// # Errors
///
/// [`CouldNotLook`] when the parser reports any error over `source` under
/// `edition`. The source is then not rewritten at all.
pub fn mark_calls(
    source: &str,
    edition: Edition,
    call: &str,
    mark: &str,
) -> Result<String, CouldNotLook> {
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut starts: Vec<usize> = parse
        .syntax_node()
        .descendants()
        .filter_map(ast::CallExpr::cast)
        .filter(|found| {
            found.expr().is_some_and(|callee| {
                let text = callee.syntax().to_string();
                text == call || text.ends_with(&format!("::{call}"))
            })
        })
        .filter(|found| !marked_boundary(found.syntax()))
        .filter_map(|found| {
            found
                .syntax()
                .ancestors()
                .find(|ancestor| ast::Stmt::can_cast(ancestor.kind()))
                .map(|statement| usize::from(statement.text_range().start()))
        })
        .collect();
    starts.sort_unstable_by(|a, b| b.cmp(a));
    starts.dedup();
    let mut edited = source.to_owned();
    for start in starts {
        let line_start = edited[..start].rfind('\n').map_or(0, |at| at + 1);
        let indent = edited[line_start..start].to_owned();
        if indent.trim().is_empty() {
            edited.insert_str(start, &format!("// {mark}\n{indent}"));
        }
    }
    Ok(edited)
}

/// The functions a door chain may start at: `root`, and each function of
/// `file` whose return type's last segment is `door`.
fn doors_of(file: &ra_ap_syntax::SyntaxNode, root: &str, door: Option<&str>) -> Vec<String> {
    let returns_door = |item: &ast::Fn| {
        let ty = item.ret_type().and_then(|ret| ret.ty())?;
        let text = ty.syntax().to_string();
        (text.rsplit("::").next() == door).then(|| item.name())?
    };
    std::iter::once(root.to_owned())
        .chain(
            file.descendants()
                .filter_map(ast::Fn::cast)
                .filter_map(|item| returns_door(&item))
                .map(|name| name.text().to_string()),
        )
        .collect()
}

/// Whether `command`'s text starts at a call of one of `doors`, or at a
/// binding one of `earlier` statements initialises with such a chain.
fn door_rooted(command: &str, doors: &[String], earlier: &[ast::Stmt]) -> bool {
    let text = command.trim();
    let end = text.find(['(', '.']).unwrap_or(text.len());
    let name = text[..end].trim();
    if text[end..].starts_with('(') {
        return doors
            .iter()
            .any(|door| name.rsplit("::").next() == Some(door.as_str()));
    }
    earlier.iter().enumerate().rev().any(|(at, statement)| {
        let ast::Stmt::LetStmt(binding) = statement else {
            return false;
        };
        matches!(binding.pat(), Some(ast::Pat::IdentPat(pat))
            if pat.name().is_some_and(|it| it.text() == name))
            && binding.initializer().is_some_and(|value| {
                door_rooted(&value.syntax().to_string(), doors, &earlier[..at])
            })
    })
}

/// `let mut <child> = <command>.spawn().expect(..);`: the child's name and the
/// command's text.
fn spawned_child(statement: &ast::Stmt) -> Option<(String, String)> {
    let ast::Stmt::LetStmt(binding) = statement else {
        return None;
    };
    let ast::Pat::IdentPat(name) = binding.pat()? else {
        return None;
    };
    let ast::Expr::MethodCallExpr(expect) = binding.initializer()? else {
        return None;
    };
    let ast::Expr::MethodCallExpr(spawn) = expect.receiver()? else {
        return None;
    };
    if !matches!(expect.name_ref()?.text(), "expect" | "unwrap")
        || spawn.name_ref()?.text() != "spawn"
        || spawn.arg_list()?.args().next().is_some()
    {
        return None;
    }
    Some((
        name.name()?.text().to_string(),
        spawn.receiver()?.syntax().to_string(),
    ))
}

/// Whether the method chain `end` passes through `<child>.stdin`, or starts at
/// `sink`, the name a block gave that pipe.
fn reaches_stdin(end: Option<ast::Expr>, child: &str, sink: Option<&str>) -> bool {
    std::iter::successors(end, |inner| match inner {
        ast::Expr::MethodCallExpr(call) => call.receiver(),
        ast::Expr::FieldExpr(field) => field.expr(),
        _ => None,
    })
    .any(|inner| match &inner {
        ast::Expr::FieldExpr(field) => {
            field.name_ref().is_some_and(|name| name.text() == "stdin")
                && field
                    .expr()
                    .is_some_and(|base| base.syntax().to_string() == child)
        }
        ast::Expr::PathExpr(path) => sink == Some(path.syntax().to_string().as_str()),
        _ => false,
    })
}

/// The names `block` gives `<child>`'s stdin, where the block holds nothing
/// but imports, those names and one expression; `None` where it does more.
fn pipe_names(block: &ast::BlockExpr, child: &str) -> Option<Vec<String>> {
    let list = block.stmt_list()?;
    let mut names = Vec::new();
    let mut expressions = usize::from(list.tail_expr().is_some());
    for statement in list.statements() {
        match statement {
            ast::Stmt::Item(ast::Item::Use(_)) => {}
            ast::Stmt::LetStmt(binding) => {
                let Some(ast::Pat::IdentPat(pat)) = binding.pat() else {
                    return None;
                };
                if !reaches_stdin(binding.initializer(), child, None) {
                    return None;
                }
                names.push(pat.name()?.text().to_string());
            }
            ast::Stmt::ExprStmt(_) => expressions += 1,
            ast::Stmt::Item(_) => return None,
        }
    }
    (expressions == 1).then_some(names)
}

/// Whether `ty` is spelled `&str`: a shared borrow, no lifetime, of the one
/// segment `str`.
fn borrowed_str(ty: &ast::Type) -> bool {
    let ast::Type::RefType(borrow) = ty else {
        return false;
    };
    borrow.mut_token().is_none()
        && borrow.lifetime().is_none()
        && borrow
            .ty()
            .is_some_and(|inner| inner.syntax().to_string() == "str")
}

/// Whether `name` is a parameter the nearest function around `node` declares
/// as `&str`, so a borrow of it would be one too many.
fn borrowed_text_parameter(node: &ra_ap_syntax::SyntaxNode, name: &str) -> bool {
    node.ancestors()
        .find_map(ast::Fn::cast)
        .and_then(|item| item.param_list())
        .is_some_and(|list| {
            list.params().any(|param| {
                param
                    .pat()
                    .is_some_and(|pat| pat.syntax().to_string() == name)
                    && param.ty().is_some_and(|ty| borrowed_str(&ty))
            })
        })
}

/// `<child>.stdin…write_all(<input>.as_bytes())…;`, discarded with `let _ =`
/// or alone in a block of its own as it may be: the input's text.
fn writes_input(statement: &ast::Stmt, child: &str) -> Option<String> {
    let written = match statement {
        ast::Stmt::ExprStmt(expression) => expression.expr()?,
        ast::Stmt::LetStmt(binding) if matches!(binding.pat(), Some(ast::Pat::WildcardPat(_))) => {
            binding.initializer()?
        }
        _ => return None,
    };
    let sinks = match &written {
        ast::Expr::BlockExpr(block) => pipe_names(block, child)?,
        _ => Vec::new(),
    };
    let write = written
        .syntax()
        .descendants()
        .filter_map(ast::MethodCallExpr::cast)
        .find(|call| {
            call.name_ref()
                .is_some_and(|name| name.text() == "write_all")
        })?;
    let rooted = reaches_stdin(write.receiver(), child, sinks.first().map(String::as_str));
    let mut args = write.arg_list()?.args();
    let (Some(ast::Expr::MethodCallExpr(bytes)), None) = (args.next(), args.next()) else {
        return None;
    };
    (rooted && bytes.name_ref()?.text() == "as_bytes")
        .then(|| bytes.receiver().map(|input| input.syntax().to_string()))
        .flatten()
}

/// `<finish>(<child>)`, `<finish>` named by its last path segment.
fn finishes_child(call: &ast::CallExpr, finish: &str, child: &str) -> bool {
    let named = call.expr().is_some_and(|callee| {
        let text = callee.syntax().to_string();
        text == finish || text.ends_with(&format!("::{finish}"))
    });
    let mut args = call.arg_list().into_iter().flat_map(|list| list.args());
    named
        && matches!((args.next(), args.next()), (Some(only), None) if only.syntax().to_string() == child)
}

/// `node`'s range widened to its whole lines: the indent before it and the
/// line end after it, so a removed statement leaves no blank line.
fn whole_lines(source: &str, node: &ra_ap_syntax::SyntaxNode) -> std::ops::Range<usize> {
    let range = node.text_range();
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
    let start = if source[line_start..start].trim().is_empty() {
        line_start
    } else {
        start
    };
    let end = source[end..]
        .find('\n')
        .filter(|at| source[end..end + at].trim().is_empty())
        .map_or(end, |at| end + at + 1);
    start..end
}

/// Whether the statement holding `node` carries a `PROCESS-BOUNDARY` comment,
/// inside it or in the comments directly above it.
fn marked_boundary(node: &ra_ap_syntax::SyntaxNode) -> bool {
    const MARK: &str = "PROCESS-BOUNDARY";
    let Some(statement) = node
        .ancestors()
        .find(|ancestor| ast::Stmt::can_cast(ancestor.kind()))
    else {
        return false;
    };
    if statement.text().to_string().contains(MARK) {
        return true;
    }
    std::iter::successors(statement.prev_sibling_or_token(), |item| {
        item.prev_sibling_or_token()
    })
    .take_while(|item| item.kind().is_trivia())
    .any(|item| item.to_string().contains(MARK))
}

/// Replace each target's name token on the tree itself.
fn edit(root: ra_ap_syntax::SyntaxNode, targets: &[ast::NameRef], to: &str) -> SyntaxEdit {
    let (editor, _) = SyntaxEditor::new(root);
    for target in targets {
        editor.replace(target.syntax(), editor.make().name_ref(to).syntax());
    }
    editor.finish()
}

/// The edited tree as text. The CST keeps every token it was not asked to
/// change, whitespace and comments included.
fn render(edit: &SyntaxEdit) -> String {
    edit.new_root().to_string()
}

/// Split every dispatch chunk into one function per case and a table.
///
/// A CHUNK is a top-level `fn` whose name starts with `chunk_prefix` and
/// whose body is exactly one `match`, every arm of which is either one or
/// more string literals with no guard, or the wildcard. Each literal arm
/// becomes `fn {case_prefix}{id}` with the chunk's own parameters and return
/// type and the arm's expression as its body, its leading comments kept above
/// it; an or-pattern names the function after its first id. The wildcard arms
/// are the chain between chunks and are dropped with the chunks. The table,
/// `const {table}`, maps every id to its function in source order.
///
/// A `fn` that is not a chunk (a guard, a binding, a statement before the
/// `match`) is left byte-for-byte, so a second run over the output changes
/// nothing.
///
/// # Errors
///
/// [`CouldNotLook`] where the source does not parse.
pub fn split_dispatch(
    source: &str,
    edition: Edition,
    chunk_prefix: &str,
    case_prefix: &str,
    table: &str,
) -> Result<String, CouldNotLook> {
    use std::fmt::Write as _;
    let parse = batten_facts::source::rust_parse(source, edition.parser());
    let errors = parse.errors();
    if !errors.is_empty() {
        return Err(CouldNotLook {
            errors: errors.len(),
        });
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut pointer: Option<String> = None;
    for function in parse.tree().items().filter_map(|item| match item {
        ast::Item::Fn(function) => Some(function),
        _ => None,
    }) {
        let Some(chunk) = dispatch_chunk(&function, chunk_prefix) else {
            continue;
        };
        let params = function
            .param_list()
            .map_or_else(String::new, |list| list.to_string());
        let ret = function
            .ret_type()
            .map_or_else(String::new, |ret| ret.to_string());
        pointer.get_or_insert_with(|| fn_pointer(&function));
        let mut generated = Vec::new();
        for (ids, comments, body) in chunk {
            let name = format!("{case_prefix}{}", slug(&ids[0]));
            let body = if body.starts_with('{') {
                body
            } else {
                format!("{{\n    {body}\n}}")
            };
            let params = unused_params(&function, &params, &body);
            generated.push(format!("{comments}fn {name}{params} {ret} {body}"));
            rows.extend(ids.into_iter().map(|id| (id, name.clone())));
        }
        let range = function.syntax().text_range();
        edits.push((
            usize::from(range.start())..usize::from(range.end()),
            generated.join("\n\n"),
        ));
    }
    if edits.is_empty() {
        return Ok(source.to_owned());
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    for (range, replacement) in edits {
        edited.replace_range(range, &replacement);
    }
    let pointer = pointer.unwrap_or_default();
    let _ = write!(
        edited,
        "\n/// Every case's scenario, by id.\nconst {table}: &[(&str, {pointer})] = &[\n"
    );
    for (id, name) in &rows {
        let _ = writeln!(edited, "    ({id:?}, {name}),");
    }
    edited.push_str("];\n");
    Ok(edited)
}

/// A chunk's literal arms: each arm's ids, the comments that lead it, and its
/// expression's text. `None` where `function` is not a chunk.
fn dispatch_chunk(function: &ast::Fn, prefix: &str) -> Option<Vec<(Vec<String>, String, String)>> {
    use ra_ap_syntax::ast::HasName as _;
    use ra_ap_syntax::{Direction, NodeOrToken, SyntaxKind};
    if !function.name()?.text().starts_with(prefix) {
        return None;
    }
    let body = function.body()?.stmt_list()?;
    if body.statements().next().is_some() {
        return None;
    }
    let ast::Expr::MatchExpr(matched) = body.tail_expr()? else {
        return None;
    };
    let mut arms = Vec::new();
    for arm in matched.match_arm_list()?.arms() {
        if arm.guard().is_some() {
            return None;
        }
        let pat = arm.pat()?;
        if matches!(pat, ast::Pat::WildcardPat(_)) {
            continue;
        }
        let pats: Vec<ast::Pat> = match pat {
            ast::Pat::OrPat(or) => or.pats().collect(),
            single => vec![single],
        };
        let mut ids = Vec::new();
        for pat in pats {
            let ast::Pat::LiteralPat(literal) = pat else {
                return None;
            };
            let text = literal.literal()?.to_string();
            ids.push(text.strip_prefix('"')?.strip_suffix('"')?.to_owned());
        }
        let mut comments: Vec<String> = arm
            .syntax()
            .siblings_with_tokens(Direction::Prev)
            .skip(1)
            .map_while(|sibling| match sibling {
                NodeOrToken::Token(token) if token.kind() == SyntaxKind::WHITESPACE => Some(None),
                NodeOrToken::Token(token) if token.kind() == SyntaxKind::COMMENT => {
                    Some(Some(token.text().to_owned()))
                }
                _ => None,
            })
            .flatten()
            .collect();
        comments.reverse();
        let comments = comments.iter().fold(String::new(), |mut all, line| {
            all.push_str(line);
            all.push('\n');
            all
        });
        arms.push((ids, comments, arm.expr()?.to_string()));
    }
    Some(arms)
}

/// `params` with each named parameter `body` never spells prefixed `_`, so a
/// case that ignores its argument compiles without an unused-variable lint.
fn unused_params(function: &ast::Fn, params: &str, body: &str) -> String {
    let mut out = params.to_owned();
    let Some(list) = function.param_list() else {
        return out;
    };
    for param in list.params() {
        let Some(ast::Pat::IdentPat(ident)) = param.pat() else {
            continue;
        };
        let Some(name) = ast::HasName::name(&ident) else {
            continue;
        };
        let name = name.text().to_string();
        if name.starts_with('_') || spells(body, &name) {
            continue;
        }
        out = out.replacen(&format!("{name}:"), &format!("_{name}:"), 1);
    }
    out
}

/// Whether `text` holds `name` as a whole identifier.
fn spells(text: &str, name: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back().is_none_or(|c| !ident(c));
        let after = text[at + name.len()..]
            .chars()
            .next()
            .is_none_or(|c| !ident(c));
        before && after
    })
}

/// `fn(<param types>) <ret>` for `function`, the table's element type.
fn fn_pointer(function: &ast::Fn) -> String {
    let types: Vec<String> = function.param_list().map_or_else(Vec::new, |list| {
        list.params()
            .filter_map(|param| param.ty().map(|ty| ty.to_string()))
            .collect()
    });
    let ret = function
        .ret_type()
        .map_or_else(String::new, |ret| format!(" {ret}"));
    format!("fn({}){ret}", types.join(", "))
}

/// A case id as a function-name suffix: lowercase, anything else `_`.
fn slug(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod add_struct_field_tests {
    use super::{Edition, add_struct_field};

    /// Fails by: a literal of the named type left without the field, a literal
    /// of another type or one already holding the field touched, a one-line
    /// literal rewritten past its brace, or a second run rewriting again.
    #[test]
    fn each_multiline_literal_of_the_type_gains_the_field_once() -> Result<(), super::CouldNotLook>
    {
        let before = "const A: Manifest = Manifest {\n    name: \"a\",\n    suggested: true,\n};\n\
                      const B: Manifest = Manifest {\n        name: \"b\",\n        suggested: false,\n        when: Some(x),\n};\n\
                      const C: Other = Other {\n    name: \"c\",\n};\n\
                      const D: Manifest = Manifest { name: \"d\", suggested: true };\n";
        let field = ("when", "None");
        let after = add_struct_field(before, Edition::E2024, ("Manifest", "name"), field)?;
        let wanted = "const A: Manifest = Manifest {\n    name: \"a\",\n    when: None,\n    suggested: true,\n};\n\
                      const B: Manifest = Manifest {\n        name: \"b\",\n        suggested: false,\n        when: Some(x),\n};\n\
                      const C: Other = Other {\n    name: \"c\",\n};\n\
                      const D: Manifest = Manifest { name: \"d\", suggested: true };\n";
        assert_eq!(after, wanted);
        let again = add_struct_field(&after, Edition::E2024, ("Manifest", "name"), field)?;
        assert_eq!(again, after);
        Ok(())
    }

    /// Fails by: a `Self { .. }` literal inside the type's own `impl` left
    /// without the field, or one inside another type's `impl` touched.
    #[test]
    fn a_self_literal_in_the_types_own_impl_gains_the_field() -> Result<(), super::CouldNotLook> {
        let before = "impl Clone for Manifest {\n    fn clone(&self) -> Self {\n        Self {\n            name: self.name,\n        }\n    }\n}\n\
                      impl Clone for Other {\n    fn clone(&self) -> Self {\n        Self {\n            name: self.name,\n        }\n    }\n}\n";
        let after = add_struct_field(
            before,
            Edition::E2024,
            ("Manifest", "name"),
            ("when", "None"),
        )?;
        let wanted = "impl Clone for Manifest {\n    fn clone(&self) -> Self {\n        Self {\n            name: self.name,\n            when: None,\n        }\n    }\n}\n\
                      impl Clone for Other {\n    fn clone(&self) -> Self {\n        Self {\n            name: self.name,\n        }\n    }\n}\n";
        assert_eq!(after, wanted);
        Ok(())
    }
}

#[cfg(test)]
mod add_pattern_alternative_tests {
    use super::{Edition, add_pattern_alternative};

    /// Fails by: an or-pattern holding `after` not gaining `add`, a decoy
    /// touched (a lone arm, a longer path, a comment, a string, an or-pattern
    /// already holding `add`, a `match` where `add` already has an arm), or a
    /// second run rewriting again.
    #[test]
    fn each_or_pattern_holding_the_neighbour_gains_the_variant() -> Result<(), super::CouldNotLook>
    {
        // Three matches: the first gains `F::B` beside `F::A`; the second
        // already joins them; the third gives `F::B` an arm of its own, so
        // joining it to the earlier arm would make that arm unreachable.
        let before = "// F::A | F::B\n\
                      const S: &str = \"F::A | F::B\";\n\
                      fn f(x: F) -> u8 {\n    match x {\n        F::A => 1,\n        F::Z | F::A => 2,\n        F::AA | F::C => 3,\n    }\n}\n\
                      fn g(x: F) -> u8 {\n    match x {\n        F::D | F::A | F::B => 4,\n    }\n}\n\
                      fn h(x: F) -> u8 {\n    match x {\n        F::Z | F::A => 5,\n        F::B => 6,\n    }\n}\n";
        let after = add_pattern_alternative(before, Edition::E2024, "F::A", "F::B")?;
        let wanted = "// F::A | F::B\n\
                      const S: &str = \"F::A | F::B\";\n\
                      fn f(x: F) -> u8 {\n    match x {\n        F::A => 1,\n        F::Z | F::A | F::B => 2,\n        F::AA | F::C => 3,\n    }\n}\n\
                      fn g(x: F) -> u8 {\n    match x {\n        F::D | F::A | F::B => 4,\n    }\n}\n\
                      fn h(x: F) -> u8 {\n    match x {\n        F::Z | F::A => 5,\n        F::B => 6,\n    }\n}\n";
        assert_eq!(after, wanted);
        let again = add_pattern_alternative(&after, Edition::E2024, "F::A", "F::B")?;
        assert_eq!(again, after);
        Ok(())
    }
}

#[cfg(test)]
mod remove_struct_field_tests {
    use super::{Edition, remove_struct_field};

    /// Fails by: a literal of the named type keeping the field, a decoy
    /// touched (another type, the struct's own definition, a comment, a
    /// string, a one-line literal), or a second run rewriting again.
    #[test]
    fn each_literal_of_the_type_loses_the_field_on_its_own_line() -> Result<(), super::CouldNotLook>
    {
        let before = "// Set { max_lines: Some(1) }\n\
                      struct Set {\n    max_lines: Option<usize>,\n}\n\
                      const S: &str = \"Set { max_lines: None }\";\n\
                      const A: Set = Set {\n    tokens: 1,\n    max_lines: Some(2),\n};\n\
                      const B: Other = Other {\n    max_lines: None,\n};\n\
                      const C: Set = Set { tokens: 3, max_lines: None };\n\
                      impl Set {\n    fn new() -> Self {\n        Self {\n            max_lines: None,\n            tokens: 0,\n        }\n    }\n}\n";
        let after = remove_struct_field(before, Edition::E2024, "Set", "max_lines")?;
        let wanted = "// Set { max_lines: Some(1) }\n\
                      struct Set {\n    max_lines: Option<usize>,\n}\n\
                      const S: &str = \"Set { max_lines: None }\";\n\
                      const A: Set = Set {\n    tokens: 1,\n};\n\
                      const B: Other = Other {\n    max_lines: None,\n};\n\
                      const C: Set = Set { tokens: 3, max_lines: None };\n\
                      impl Set {\n    fn new() -> Self {\n        Self {\n            tokens: 0,\n        }\n    }\n}\n";
        assert_eq!(after, wanted);
        let again = remove_struct_field(&after, Edition::E2024, "Set", "max_lines")?;
        assert_eq!(again, after);
        Ok(())
    }
}

#[cfg(test)]
mod production_tests {
    use super::{Edition, production_text};

    /// The count a ratchet's production measure takes of `needle`.
    fn counted(source: &str, needle: &str) -> usize {
        production_text(source, Edition::E2024)
            .matches(needle)
            .count()
    }

    /// Fails by: a test module's site still counted, or a site moved from it
    /// into production code leaving the count where it was (CLOUD-3134).
    #[test]
    fn a_site_moved_out_of_a_test_module_is_counted() {
        let in_test = "fn run() {}\n#[cfg(test)]\nmod tests {\n    fn t() { slurp(); }\n}\n";
        let in_production = "fn run() { slurp(); }\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n";
        assert_eq!(counted(in_test, "slurp("), 0);
        assert_eq!(counted(in_production, "slurp("), 1);
    }

    /// Fails by: `not(test)` blanked as test code, or `all(test, ..)` kept.
    #[test]
    fn only_a_cfg_naming_test_outside_not_blanks() {
        let source =
            "#[cfg(not(test))]\nfn live() { a(); }\n#[cfg(all(test, unix))]\nfn probe() { a(); }\n";
        assert_eq!(counted(source, "a()"), 1);
    }

    /// Fails by: a `cfg(test)` spelled in a string or comment blanking code,
    /// or a blanked line shifting the lines after it.
    #[test]
    fn text_is_not_an_attribute_and_lines_hold() {
        let source = "// #[cfg(test)]\nfn a() { let s = \"#[cfg(test)]\"; slurp(); }\n";
        assert_eq!(counted(source, "slurp()"), 1);
        let blanked = production_text("#[cfg(test)]\nfn t() {\n}\nfn keep() {}\n", Edition::E2024);
        assert_eq!(blanked.lines().count(), 4);
        assert_eq!(blanked.lines().nth(3), Some("fn keep() {}"));
    }
}
