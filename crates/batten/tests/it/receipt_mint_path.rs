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
    let mut off = Vec::new();
    for path in common::rust_sources() {
        let shown = path.display().to_string();
        if !shown.contains("/src/") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        for function in step_writes(&source) {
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
