//! COMPILE TIME FIRST, HELD (`rules/rust.md`, "Compile time first"): the
//! shapes that keep a rule out of the type system are counted over the
//! production source of every crate, and each count only goes down.
//!
//! Counted outside test code (`#[cfg(test)]` items and `#[test]` functions):
//! - `literal_comparison`: `==`/`!=` with a string literal, outside a parser
//!   (`impl FromStr`, `impl TryFrom`, a `fn parse*`) — text compared past the
//!   edge instead of a variant matched;
//! - `string_state_field`: a field named for a state (`state`, `status`,
//!   `stage`, `phase`, `mode`, `kind`) whose type is text;
//! - `match_as_str`: a `match` on `.as_str()`;
//! - `discarded_validator`: a `fn is_valid*`/`validate*` returning `bool` or
//!   `Result<()>` — a check whose result can be dropped;
//! - `hidden_panic`: `.unwrap()`, `.expect(..)`, `panic!`, `unreachable!`,
//!   `todo!`, `unimplemented!`.
//!
//! The census is syntax, not text (`rules/scanning.md`): a comparison inside a
//! comment or a string is not a comparison.

use std::collections::BTreeMap;
use std::path::Path;

use syn::visit::Visit;

use crate::common::at_root;

const BASELINE: &str = "bench/suites/STRINGLY";
const STATE_NAMES: [&str; 6] = ["state", "status", "stage", "phase", "mode", "kind"];
const PANIC_MACROS: [&str; 4] = ["panic", "unreachable", "todo", "unimplemented"];

/// The five counts, by name, in a stable order.
type Counts = BTreeMap<&'static str, usize>;

fn zero() -> Counts {
    [
        "discarded_validator",
        "hidden_panic",
        "literal_comparison",
        "match_as_str",
        "string_state_field",
    ]
    .into_iter()
    .map(|name| (name, 0))
    .collect()
}

#[derive(Default)]
struct Census {
    counts: Counts,
    /// Nesting depth inside a parser (`impl FromStr`/`TryFrom`, `fn parse*`).
    parser: usize,
}

/// An item compiled only under test: `#[test]`, or a `cfg` predicate that
/// holds only when `test` does — `test` itself, or `all(…)` with `test` among
/// its terms. `any(test, …)` also compiles outside tests, so it is shipped code.
fn is_test_item(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let path = attr.path();
        path.is_ident("test")
            || (path.is_ident("cfg")
                && attr
                    .parse_args::<syn::Meta>()
                    .is_ok_and(|meta| only_under_test(&meta)))
    })
}

fn only_under_test(meta: &syn::Meta) -> bool {
    match meta {
        syn::Meta::Path(path) => path.is_ident("test"),
        syn::Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|terms| terms.iter().any(only_under_test)),
        syn::Meta::List(_) | syn::Meta::NameValue(_) => false,
    }
}

fn is_text(ty: &syn::Type) -> bool {
    match ty {
        syn::Type::Path(path) => path.path.segments.last().is_some_and(|segment| {
            segment.ident == "String"
                || (segment.ident == "Option"
                    && matches!(&segment.arguments, syn::PathArguments::AngleBracketed(args)
                        if args.args.iter().any(|arg| matches!(arg, syn::GenericArgument::Type(inner) if is_text(inner)))))
        }),
        syn::Type::Reference(reference) => {
            matches!(&*reference.elem, syn::Type::Path(path) if path.path.is_ident("str"))
        }
        _ => false,
    }
}

fn is_str_literal(expr: &syn::Expr) -> bool {
    matches!(expr, syn::Expr::Lit(lit) if matches!(lit.lit, syn::Lit::Str(_)))
}

fn returns_dropped_check(output: &syn::ReturnType) -> bool {
    let syn::ReturnType::Type(_, ty) = output else {
        return false;
    };
    let syn::Type::Path(path) = &**ty else {
        return false;
    };
    let Some(last) = path.path.segments.last() else {
        return false;
    };
    last.ident == "bool"
        || (last.ident == "Result"
            && matches!(&last.arguments, syn::PathArguments::AngleBracketed(args)
                if matches!(args.args.first(), Some(syn::GenericArgument::Type(syn::Type::Tuple(unit))) if unit.elems.is_empty())))
}

impl Census {
    fn bump(&mut self, name: &'static str) {
        *self.counts.entry(name).or_insert(0) += 1;
    }
}

impl<'ast> Visit<'ast> for Census {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !is_test_item(&item.attrs) {
            syn::visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if is_test_item(&item.attrs) {
            return;
        }
        self.visit_fn_like(&item.sig, |me| syn::visit::visit_item_fn(me, item));
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if is_test_item(&item.attrs) {
            return;
        }
        self.visit_fn_like(&item.sig, |me| syn::visit::visit_impl_item_fn(me, item));
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if is_test_item(&item.attrs) {
            return;
        }
        let parser = item.trait_.as_ref().is_some_and(|(path, _)| {
            path.segments
                .last()
                .is_some_and(|segment| segment.ident == "FromStr" || segment.ident == "TryFrom")
        });
        self.parser += usize::from(parser);
        syn::visit::visit_item_impl(self, item);
        self.parser -= usize::from(parser);
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        if field
            .ident
            .as_ref()
            .is_some_and(|name| STATE_NAMES.iter().any(|state| name == state))
            && is_text(&field.ty)
        {
            self.bump("string_state_field");
        }
        syn::visit::visit_field(self, field);
    }

    fn visit_expr_binary(&mut self, expr: &'ast syn::ExprBinary) {
        if self.parser == 0
            && matches!(expr.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_))
            && (is_str_literal(&expr.left) || is_str_literal(&expr.right))
        {
            self.bump("literal_comparison");
        }
        syn::visit::visit_expr_binary(self, expr);
    }

    fn visit_expr_match(&mut self, expr: &'ast syn::ExprMatch) {
        if matches!(&*expr.expr, syn::Expr::MethodCall(call) if call.method == "as_str") {
            self.bump("match_as_str");
        }
        syn::visit::visit_expr_match(self, expr);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "unwrap" || call.method == "expect" {
            self.bump("hidden_panic");
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| PANIC_MACROS.iter().any(|name| segment.ident == name))
        {
            self.bump("hidden_panic");
        }
        syn::visit::visit_macro(self, mac);
    }
}

impl Census {
    fn visit_fn_like(&mut self, sig: &syn::Signature, walk: impl FnOnce(&mut Self)) {
        let name = sig.ident.to_string();
        if (name.starts_with("is_valid") || name.starts_with("validate"))
            && returns_dropped_check(&sig.output)
        {
            self.bump("discarded_validator");
        }
        let parser = name.starts_with("parse");
        self.parser += usize::from(parser);
        walk(self);
        self.parser -= usize::from(parser);
    }
}

/// The five counts over one source text; an unparseable file counts nothing.
fn census(source: &str) -> Counts {
    let mut census = Census {
        counts: zero(),
        parser: 0,
    };
    if let Ok(file) = syn::parse_file(source) {
        census.visit_file(&file);
    }
    census.counts
}

fn add(total: &mut Counts, more: &Counts) {
    for (name, count) in more {
        *total.entry(name).or_insert(0) += count;
    }
}

/// The counts over every `.rs` file under `dir`, `tests` directories excluded.
fn tree(dir: &Path, total: &mut Counts) {
    for entry in std::fs::read_dir(dir).expect("a source directory lists") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            if path.file_name().is_none_or(|name| name != "tests") {
                tree(&path, total);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = batten::fsio::stream::source_text(&path).expect("a source reads");
            add(total, &census(&source));
        }
    }
}

fn production_counts() -> Counts {
    let mut total = zero();
    for entry in std::fs::read_dir(at_root("crates")).expect("crates lists") {
        let src = entry.expect("a crate").path().join("src");
        if src.is_dir() {
            tree(&src, &mut total);
        }
    }
    total
}

fn committed() -> Counts {
    let text =
        batten::fsio::stream::source_text(at_root(BASELINE)).expect("the baseline is committed");
    let mut counts = zero();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (name, count) = line
            .split_once(' ')
            .expect("a baseline line is `name count`");
        let key = *counts
            .keys()
            .find(|known| **known == name)
            .unwrap_or_else(|| panic!("{BASELINE} names an unknown count `{name}`"));
        counts.insert(
            key,
            count.trim().parse().expect("a baseline count is a number"),
        );
    }
    counts
}

#[test]
fn each_shape_is_counted_and_test_code_is_not() {
    let source = r#"
        struct Row { status: String, name: String, mode: Option<String>, kind: Kind }
        fn decide(row: &Row) -> u8 {
            // row.status == "x" in a comment is not a comparison
            if row.status == "In Progress" { return 1; }
            match row.name.as_str() { "a" => 2, _ => 3 }
        }
        fn is_valid_name(name: &str) -> bool { !name.is_empty() }
        fn validate(row: &Row) -> Result<(), String> { Ok(()) }
        fn validated(row: &Row) -> Result<Name, String> { todo!() }
        fn hidden(x: Option<u8>) -> u8 { x.unwrap() }
        impl std::str::FromStr for Kind {
            type Err = ();
            fn from_str(text: &str) -> Result<Self, ()> { if text == "a" { Ok(Kind::A) } else { Err(()) } }
        }
        fn parse_kind(text: &str) -> bool { text == "b" }
        #[cfg(test)]
        mod tests { fn t() { assert!("a" == "a"); Some(1).unwrap(); } }
        #[cfg(all(test, feature = "memory"))]
        mod gated { fn t() { let _ = "a" == "b"; Some(1).unwrap(); } }
        #[cfg(any(test, feature = "memory"))]
        fn shipped_with_a_feature() -> bool { "c" == "d" }
        #[test]
        fn alone() { let _ = "a" != "b"; }
    "#;
    let counts = census(source);
    assert_eq!(
        counts["string_state_field"], 2,
        "status and mode are text state"
    );
    assert_eq!(
        counts["literal_comparison"], 2,
        "the one outside a parser and test, and the one `any(test, …)` ships; \
         `all(test, …)` is test code"
    );
    assert_eq!(counts["match_as_str"], 1);
    assert_eq!(
        counts["discarded_validator"], 2,
        "a bool and a unit result; a witness is not"
    );
    assert_eq!(counts["hidden_panic"], 2, "todo! and unwrap outside tests");
}

#[test]
fn stringly_state_only_ratchets_down() {
    let measured = production_counts();
    let committed = committed();
    let rendered = measured
        .iter()
        .fold(String::new(), |mut out, (name, count)| {
            use std::fmt::Write as _;
            let _ = writeln!(out, "{name} {count}");
            out
        });
    let grown: Vec<String> = measured
        .iter()
        .filter(|(name, count)| **count > committed[*name])
        .map(|(name, count)| format!("{name} {count} > {}", committed[name]))
        .collect();
    assert!(
        grown.is_empty(),
        "a shape that keeps a rule out of the type system grew ({grown:?}); \
         parse it into a type instead (rules/rust.md, Compile time first)"
    );
    assert_eq!(
        measured, committed,
        "a count went down: commit {BASELINE} as\n{rendered}so the ratchet holds the gain"
    );
}
