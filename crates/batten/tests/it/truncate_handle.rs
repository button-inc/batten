//! Every truncation names the write handle it goes through (CLOUD-2055).
//!
//! # Why this tier exists
//!
//! Windows grants an append-only handle `FILE_APPEND_DATA` and not
//! `FILE_WRITE_DATA`, so `set_len` through one is access-denied there while Unix
//! allows it. `cross-check` only type-checks the windows target, so on #1056 the
//! refusal surfaced on CI's windows leg alone.
//!
//! # Why a tier and not a clippy ban
//!
//! A `disallowed-methods` row was tried first. Every legitimate site then needs an
//! `#[expect(clippy::disallowed_methods)]`, and `waiver add refused` holds that
//! count non-increasing — the two gates contradicted each other. This tier decides
//! the property itself, so a correct site needs no waiver: the receiver of every
//! `.set_len(` is an `OpenOptions` chain written inline, carrying `.write(true)`
//! and no `.append(…)`. A handle held in a variable is refused, because its
//! access mode is not visible at the call.

use crate::common;

use std::path::{Path, PathBuf};

use syn::visit::Visit;

/// What the receiver chain of one `set_len` call opens its handle with.
#[derive(Default)]
struct Chain {
    writes: bool,
    appends: bool,
}

impl Chain {
    fn through_a_write_handle(&self) -> bool {
        self.writes && !self.appends
    }
}

fn is_true(expr: &syn::Expr) -> bool {
    matches!(
        expr,
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Bool(flag),
            ..
        }) if flag.value
    )
}

/// Walk a receiver down through method calls, `?` and parentheses.
fn chain_of(mut expr: &syn::Expr) -> Chain {
    let mut chain = Chain::default();
    loop {
        match expr {
            syn::Expr::MethodCall(call) => {
                match call.method.to_string().as_str() {
                    "write" if call.args.len() == 1 && call.args.first().is_some_and(is_true) => {
                        chain.writes = true;
                    }
                    "append" => chain.appends = true,
                    _ => {}
                }
                expr = &call.receiver;
            }
            syn::Expr::Try(inner) => expr = &inner.expr,
            syn::Expr::Paren(inner) => expr = &inner.expr,
            _ => return chain,
        }
    }
}

#[derive(Default)]
struct Truncations {
    sites: usize,
    refused: Vec<usize>,
}

impl<'ast> Visit<'ast> for Truncations {
    /// A `StorageBackend`'s `set_len` is redb sizing its own store through
    /// that trait, no file handle's truncation, so its impl is not walked.
    fn visit_item_impl(&mut self, block: &'ast syn::ItemImpl) {
        let backend = block.trait_.as_ref().is_some_and(|(path, _)| {
            path.segments
                .last()
                .is_some_and(|last| last.ident == "StorageBackend")
        });
        if !backend {
            syn::visit::visit_item_impl(self, block);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "set_len" {
            self.sites += 1;
            let chain = chain_of(&call.receiver);
            if !chain.through_a_write_handle() {
                self.refused.push(call.method.span().start().line);
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

/// `(sites, refused pointers)` for one source.
fn findings(label: &str, source: &str) -> (usize, Vec<String>) {
    let file = syn::parse_file(source).expect("every crate source parses");
    let mut truncations = Truncations::default();
    truncations.visit_file(&file);
    let refused = truncations
        .refused
        .iter()
        .map(|line| format!("{label}:{line}"))
        .collect();
    (truncations.sites, refused)
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read a source directory") {
        let path = entry.expect("a source directory entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// THE GATE: every `set_len` in every crate's `src` truncates through an inline
/// write handle.
#[test]
fn every_truncation_goes_through_a_write_handle() {
    // THE GATE OVER A SYNTHETIC PAIR, THE TREE IN `tree-lints` (CLOUD-2904): a
    // file truncating through an inline write chain is judged and admitted; a
    // file truncating through a variable is named by its label. Every crate's
    // `src` is `truncations_over_the_tree`'s.
    let chained = "fn f(p: &std::path::Path) -> std::io::Result<()> {\n    \
                   std::fs::OpenOptions::new().write(true).open(p)?.set_len(0)\n}\n"
        .to_owned();
    let (sites, refused) = tally(&[("ok.rs".to_owned(), chained)]);
    assert_eq!((sites, refused), (1, Vec::new()));
    let held =
        "fn f(file: std::fs::File) -> std::io::Result<()> {\n    file.set_len(0)\n}\n".to_owned();
    let (_, refused) = tally(&[("held.rs".to_owned(), held)]);
    assert_eq!(refused, ["held.rs:2"]);
    // A store backend's own sizing is no file's; any other impl's is judged.
    let within = |of: &str| {
        let source = format!("impl {of} for V {{\nfn s(&self) {{ self.bytes.set_len(1) }}\n}}\n");
        tally(&[("impl.rs".to_owned(), source)]).1
    };
    assert!(within("redb::StorageBackend").is_empty());
    assert_eq!(within("Other"), ["impl.rs:2"]);
}

/// Truncations judged and every refusal across `sources` (`(label, text)`).
fn tally(sources: &[(String, String)]) -> (usize, Vec<String>) {
    let mut sites = 0;
    let mut refused = Vec::new();
    for (label, source) in sources {
        let (count, mut found) = findings(label, source);
        sites += count;
        refused.append(&mut found);
    }
    (sites, refused)
}

#[test]
#[ignore = "the whole-tree half of this file, run by the `tree-lints` step"]
fn truncations_over_the_tree() {
    let crates = common::at_root("crates");
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(&crates).expect("read crates/") {
        let src = entry.expect("a crate entry").path().join("src");
        if src.is_dir() {
            rust_sources(&src, &mut paths);
        }
    }
    paths.sort();
    let sources: Vec<(String, String)> = paths
        .iter()
        .map(|path| {
            let source = batten::fsio::stream::source_text(path).expect("read a crate source");
            let label = path
                .strip_prefix(&crates)
                .unwrap_or(path)
                .display()
                .to_string();
            (label, source)
        })
        .collect();
    let (sites, refused) = tally(&sources);
    assert!(sites > 0, "a gate that found no truncation judged nothing");
    assert!(
        refused.is_empty(),
        "{sites} truncation(s) judged; not through an inline write handle: {refused:#?}"
    );
}

#[test]
fn a_truncation_through_a_write_chain_passes() {
    let source = "fn f(p: &std::path::Path) -> std::io::Result<()> {\n    std::fs::OpenOptions::new().write(true).open(p)?.set_len(0)\n}\n";
    assert_eq!(findings("fixture.rs", source), (1, Vec::new()));
}

#[test]
fn a_truncation_through_a_variable_is_named() {
    let source = "fn f(file: &std::fs::File) -> std::io::Result<()> {\n    file.set_len(0)\n}\n";
    assert_eq!(
        findings("fixture.rs", source),
        (1, vec!["fixture.rs:2".to_owned()])
    );
}

#[test]
fn a_truncation_through_an_append_chain_is_named() {
    let source = "fn f(p: &std::path::Path) -> std::io::Result<()> {\n    std::fs::OpenOptions::new().write(true).append(true).open(p)?.set_len(0)\n}\n";
    assert_eq!(
        findings("fixture.rs", source),
        (1, vec!["fixture.rs:2".to_owned()])
    );
}
