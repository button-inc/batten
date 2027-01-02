//! NO PROCESS-WIDE STATE STANDS IN FOR A VALUE PASSED DOWN (CLOUD-2904 AU30;
//! `rules/rust/types.md`, the findings of the `RustBelt` papers; `rules/rust/tests.md`, Fresh
//! Fixture): two runs in one process — two in-process cases, a lap and its
//! hook — share a mutable static, so one reads the other's state. Each
//! production file's count of unmarked mutable statics only goes down, and a
//! file at zero stays at zero.
//!
//! Counted outside test code (`#[cfg(test)]` items and `#[test]` functions),
//! nested statics included:
//! - a `static mut`;
//! - a `static` whose type holds a lock (`Mutex`, `RwLock`, `Condvar`), an
//!   atomic, a cell (`Cell`, `RefCell`), or a set-once slot (`OnceLock`,
//!   `OnceCell`, `Once`): state written at run time.
//!
//! Not counted: a `static` of immutable data, including a `LazyLock` over
//! one (a compiled pattern, a table) — computed once, the same for every run.
//!
//! A static that is the PROCESS'S by nature — a signal registry, the one
//! reactor thread, a registry of the children this process must reap — carries
//! `// PROCESS-WIDE: <reason>` on the line above it (or above its first
//! attribute) and is not counted. A marker without a reason counts.

use std::collections::BTreeMap;
use std::path::Path;

use syn::spanned::Spanned as _;
use syn::visit::Visit;

use crate::common::at_root;

const BASELINE: &str = "bench/suites/STATICS";

const MARKER: &str = "// PROCESS-WIDE:";

/// A type holding one of these is state written at run time.
const STATEFUL: [&str; 9] = [
    "Mutex", "RwLock", "Condvar", "Cell", "RefCell", "OnceLock", "OnceCell", "Once", "LazyCell",
];

/// Counts by repository-relative source path; a path absent counts zero.
type Counts = BTreeMap<String, usize>;

struct Census<'src> {
    lines: Vec<&'src str>,
    count: usize,
}

fn is_test_item(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let path = attr.path();
        path.is_ident("test")
            || (path.is_ident("cfg")
                && attr
                    .parse_args::<syn::Meta>()
                    .is_ok_and(|meta| meta.path().is_ident("test")))
    })
}

/// Whether a type names a stateful type anywhere in its paths.
#[derive(Default)]
struct HoldsState(bool);

impl<'ast> Visit<'ast> for HoldsState {
    fn visit_path_segment(&mut self, segment: &'ast syn::PathSegment) {
        let name = segment.ident.to_string();
        self.0 |= STATEFUL.contains(&name.as_str()) || name.starts_with("Atomic");
        syn::visit::visit_path_segment(self, segment);
    }
}

/// Whether a static's type holds state written at run time.
fn stateful(ty: &syn::Type) -> bool {
    let mut holds = HoldsState::default();
    holds.visit_type(ty);
    holds.0
}

impl Census<'_> {
    /// Whether the line above the item's first line carries a reasoned marker.
    fn marked(&self, item: &syn::ItemStatic) -> bool {
        let first = item
            .attrs
            .iter()
            .map(|attr| attr.span().start().line)
            .chain(std::iter::once(item.static_token.span.start().line))
            .min()
            .unwrap_or(0);
        first
            .checked_sub(2)
            .and_then(|above| self.lines.get(above))
            .and_then(|line| line.trim().strip_prefix(MARKER))
            .is_some_and(|reason| !reason.trim().is_empty())
    }
}

impl<'ast> Visit<'ast> for Census<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !is_test_item(&item.attrs) {
            syn::visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !is_test_item(&item.attrs) {
            syn::visit::visit_item_fn(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !is_test_item(&item.attrs) {
            syn::visit::visit_impl_item_fn(self, item);
        }
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if !is_test_item(&item.attrs) {
            syn::visit::visit_item_impl(self, item);
        }
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        let mutable = matches!(item.mutability, syn::StaticMutability::Mut(_));
        if !is_test_item(&item.attrs) && (mutable || stateful(&item.ty)) && !self.marked(item) {
            self.count += 1;
        }
        syn::visit::visit_item_static(self, item);
    }
}

/// The count over one source text; an unparseable file counts nothing.
fn census(source: &str) -> usize {
    let mut census = Census {
        lines: source.lines().collect(),
        count: 0,
    };
    if let Ok(file) = syn::parse_file(source) {
        census.visit_file(&file);
    }
    census.count
}

/// Every `.rs` file under `dir`, `tests` directories excluded, counted into
/// `counts` by its path relative to `root`.
fn tree(root: &Path, dir: &Path, counts: &mut Counts) {
    for entry in std::fs::read_dir(dir).expect("a source directory lists") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            if path.file_name().is_none_or(|name| name != "tests") {
                tree(root, &path, counts);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = batten::fsio::stream::source_text(&path).expect("a source reads");
            let count = census(&source);
            if count > 0 {
                let relative = path.strip_prefix(root).expect("under the root");
                counts.insert(relative.to_string_lossy().into_owned(), count);
            }
        }
    }
}

fn production_counts() -> Counts {
    let root = at_root("");
    let mut counts = Counts::new();
    for entry in std::fs::read_dir(at_root("crates")).expect("crates lists") {
        let src = entry.expect("a crate").path().join("src");
        if src.is_dir() {
            tree(&root, &src, &mut counts);
        }
    }
    counts
}

fn committed() -> Counts {
    let text =
        batten::fsio::stream::source_text(at_root(BASELINE)).expect("the baseline is committed");
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (path, count) = line
                .rsplit_once(' ')
                .expect("a baseline line is `path count`");
            (
                path.to_owned(),
                count.trim().parse().expect("a baseline count is a number"),
            )
        })
        .collect()
}

#[test]
fn each_unmarked_mutable_static_is_counted_and_constants_and_test_code_are_not() {
    let source = r#"
        static PARSES: std::sync::atomic::AtomicUsize = AtomicUsize::new(0);
        static mut RAW: u8 = 0;
        static SLOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        static HELD: LazyLock<Mutex<Vec<u8>>> = LazyLock::new(Default::default);
        #[expect(clippy::x, reason = "y")]
        static CELL: std::cell::RefCell<u8> = RefCell::new(0);
        fn body() {
            static INNER: AtomicU64 = AtomicU64::new(0);
        }
        // PROCESS-WIDE:
        static REASONLESS: Mutex<u8> = Mutex::new(0);
        // PROCESS-WIDE: the one signal registry the kernel delivers to
        static SIGNALS: Mutex<u8> = Mutex::new(0);
        // PROCESS-WIDE: the one reactor thread
        #[expect(clippy::x, reason = "y")]
        static REACTOR: OnceLock<u8> = OnceLock::new();
        static PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new("x").unwrap());
        static NAMES: &[&str] = &["Mutex"];
        const COUNT: AtomicUsize = AtomicUsize::new(0);
        // static FAKE: Mutex<u8> in a comment
        const TEXT: &str = "static S: Mutex<u8> = Mutex::new(0);";
        #[cfg(test)]
        mod tests { static T: Mutex<u8> = Mutex::new(0); }
        #[test]
        fn alone() { static U: AtomicBool = AtomicBool::new(false); }
    "#;
    assert_eq!(
        census(source),
        7,
        "an atomic, a `static mut`, a `OnceLock`, a lock inside a `LazyLock`, a `RefCell` \
         under an attribute, a nested atomic and a reasonless marker; never a reasoned \
         marker (above the static or its attribute), immutable data, a `const`, a comment, \
         a string or test code"
    );
}

#[test]
fn unmarked_mutable_statics_only_ratchet_down() {
    let measured = production_counts();
    let committed = committed();
    let rendered = measured
        .iter()
        .fold(String::new(), |mut out, (path, count)| {
            use std::fmt::Write as _;
            let _ = writeln!(out, "{path} {count}");
            out
        });
    let grown: Vec<String> = measured
        .iter()
        .filter(|(path, count)| **count > committed.get(*path).copied().unwrap_or(0))
        .map(|(path, count)| {
            format!(
                "{path} {count} > {}",
                committed.get(path).copied().unwrap_or(0)
            )
        })
        .collect();
    assert!(
        grown.is_empty(),
        "production code added process-wide state ({grown:?}); pass the value down from the \
         run instead, or mark a static the process owns by nature `{MARKER} <reason>`"
    );
    assert_eq!(
        measured, committed,
        "a count went down: commit {BASELINE} as\n{rendered}so the ratchet holds the gain"
    );
}
