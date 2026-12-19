//! One mint path for a step receipt (CLOUD-1544 V3).
//!
//! A receipt is a row of the unit store's `step` table, and every such row is
//! written through `step.rs`'s `receipt_write` or `slot_write`. That is where
//! a row gets its origin and its minter (V1), and where retention and revocation
//! can find it. A write to the table from anywhere else mints a receipt those
//! two do not see, so this census fails the suite on one.
//!
//! The question is syntax: which function encloses a method call whose first
//! argument names the table. A text scan cannot tell a call from one quoted in
//! a comment or a string, nor which function holds it. `syn` sees both.

use std::path::Path;

use syn::visit::Visit;

use crate::common;

/// The store methods that write a row.
const WRITES: [&str; 2] = ["put", "put_many"];

/// The one mint path: (file, enclosing function).
const MINT_PATH: [(&str, &str); 2] = [
    ("crates/batten/src/step.rs", "receipt_write"),
    ("crates/batten/src/step.rs", "slot_write"),
];

/// Every write to the `step` table in `source`, as the enclosing function.
pub(crate) fn step_writes(source: &str) -> Vec<String> {
    struct Census {
        function: Vec<String>,
        found: Vec<String>,
    }
    impl<'ast> Visit<'ast> for Census {
        // A TEST MODULE MINTS NOTHING THE ENGINE SHIPS: its writes exercise
        // the store, and no binary carries them.
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            let test_only = item.attrs.iter().any(|attr| {
                attr.path().is_ident("cfg")
                    && attr
                        .parse_args::<syn::Ident>()
                        .is_ok_and(|ident| ident == "test")
            });
            if !test_only {
                syn::visit::visit_item_mod(self, item);
            }
        }
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            self.function.push(item.sig.ident.to_string());
            syn::visit::visit_item_fn(self, item);
            self.function.pop();
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            self.function.push(item.sig.ident.to_string());
            syn::visit::visit_impl_item_fn(self, item);
            self.function.pop();
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let names_step = call.args.first().is_some_and(|arg| {
                matches!(arg, syn::Expr::Path(path)
                    if path.path.segments.last().is_some_and(|last| last.ident == "STEP"))
            });
            if names_step && WRITES.iter().any(|write| call.method == write) {
                self.found
                    .push(self.function.last().cloned().unwrap_or_default());
            }
            syn::visit::visit_expr_method_call(self, call);
        }
    }
    let Ok(file) = syn::parse_file(source) else {
        return Vec::new();
    };
    let mut census = Census {
        function: Vec::new(),
        found: Vec::new(),
    };
    census.visit_file(&file);
    census.found
}

/// Every write to the `step` table outside [`MINT_PATH`], as `file: function`,
/// across the workspace's sources.
pub(crate) fn off_path_mints() -> Vec<String> {
    let sources: Vec<(String, String)> = common::rust_sources()
        .into_iter()
        .filter_map(|path| {
            let source = batten::fsio::stream::source_text(&path).ok()?;
            Some((path.display().to_string(), source))
        })
        .collect();
    off_path(&sources)
}

/// Every write to the `step` table in `sources` (`(shown, text)`) standing in a
/// library source outside [`MINT_PATH`], as `file: function`.
pub(crate) fn off_path(sources: &[(String, String)]) -> Vec<String> {
    let mut off = Vec::new();
    for (shown, source) in sources {
        if !shown.contains("/src/") {
            continue;
        }
        for function in step_writes(source) {
            let on_path = MINT_PATH
                .iter()
                .any(|(file, named)| shown.ends_with(file) && *named == function);
            if !on_path {
                off.push(format!("{shown}: {function}"));
            }
        }
    }
    off
}

/// Fails by: a store, verb or helper that writes a step receipt with its own
/// `put`, so its rows carry no minter and no revocation can find them.
#[test]
fn no_receipt_is_minted_outside_the_mint_path() {
    // THE JUDGEMENT OVER A SYNTHETIC SET, THE TREE IN `tree-lints` (CLOUD-2904):
    // a write in the mint path's own function is admitted, the same write in any
    // other library function is named, and one under `tests/` is not judged.
    // Every crate source is `mints_over_the_tree`'s.
    let (file, minter) = MINT_PATH[0];
    let write = |name: &str| format!("fn {name}() {{ units.put(unit_store::STEP, k, v, c); }}\n");
    let on = (format!("crates/x/{file}"), write(minter));
    let stray = ("crates/x/src/other.rs".to_owned(), write("rogue"));
    let test = ("crates/x/tests/it.rs".to_owned(), write("rogue"));
    assert!(
        off_path(&[on.clone(), test]).is_empty(),
        "the mint path and a test are admitted"
    );
    assert_eq!(off_path(&[on, stray]), ["crates/x/src/other.rs: rogue"]);
}

#[test]
#[ignore = "the whole-tree half of this file, run by the `tree-lints` step"]
fn mints_over_the_tree() {
    let off = off_path_mints();
    assert!(off.is_empty(), "receipts minted off the mint path: {off:?}");
}

/// Fails by: a census that sees no write, so the gate above passes on nothing,
/// or one that misses a write in an `impl` method or reads a quoted call.
#[test]
fn the_census_sees_each_shape_of_write() {
    let source = r#"
        fn receipt_write() { units.put(unit_store::STEP, k, v, c); }
        impl S { fn other(&self) { self.units.put_many(STEP, rows, c); } }
        fn quoted() { let _ = "units.put(STEP, k, v, c)"; }
        fn elsewhere() { units.put(unit_store::FACTS, k, v, c); }
        #[cfg(test)]
        mod tests { fn exercised() { units.put(STEP, k, v, c); } }
    "#;
    assert_eq!(step_writes(source), ["receipt_write", "other"]);
    let path = Path::new(MINT_PATH[0].0);
    assert!(
        common::at_root("").join(path).is_file(),
        "the mint path names a file that exists"
    );
}
