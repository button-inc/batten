//! THE FILESYSTEM IS A SEAM, HELD (`rules/rust/boundaries.md`, gate 6): every
//! production read or write of the disk goes through the run's
//! `fsio::files::Files`, so a case can hand the run an in-memory tree. Each
//! source file's count of direct disk reach only goes down, and a file at zero
//! stays at zero.
//!
//! Counted outside test code (`#[cfg(test)]` items and `#[test]` functions):
//! - a call through `std::fs`, `compio::fs`, or a bare `fs::` path;
//! - a call through `fsio` other than its `files` seam (`fsio::stream`,
//!   `fsio::durable`, the bounded readers): the disk by another name — but not
//!   a `stream::…_of` adaptor, which takes a reader the seam opened;
//! - `File::open`/`create`/`create_new`/`options` and `OpenOptions::new`;
//! - a path query taking no argument (`is_file`, `is_dir`, `exists`,
//!   `try_exists`, `metadata`, `symlink_metadata`, `read_dir`,
//!   `canonicalize`, `read_link`): `Path`'s own, never the seam's, whose
//!   queries take the path.
//!
//! `batten-fsio` is the seam's implementation, so it is not counted. The census
//! is syntax, not text (`rules/scanning.md`): a call in a comment or a string is
//! not a call.

use std::collections::BTreeMap;
use std::path::Path;

use syn::visit::Visit;

use crate::common::at_root;

const BASELINE: &str = "bench/suites/DISK";

/// The crate holding the seam itself.
const SEAM: &str = "crates/batten-fsio";

const PATH_QUERIES: [&str; 9] = [
    "is_file",
    "is_dir",
    "exists",
    "try_exists",
    "metadata",
    "symlink_metadata",
    "read_dir",
    "canonicalize",
    "read_link",
];

const OPENERS: [&str; 4] = ["open", "create", "create_new", "options"];

/// Counts by repository-relative source path; a path absent counts zero.
type Counts = BTreeMap<String, usize>;

#[derive(Default)]
struct Census {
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

/// Whether a called path reaches the disk directly.
fn reaches_disk(path: &syn::Path) -> bool {
    let names: Vec<String> = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    let through_fs = names.iter().enumerate().any(|(at, name)| {
        name == "fs"
            && at + 1 < names.len()
            && (at == 0 || names[at - 1] == "std" || names[at - 1] == "compio")
    });
    // A `stream::…_of` adaptor takes a reader, never a path: over a reader the
    // seam opened, it reaches no disk of its own.
    let adaptor = names.last().is_some_and(|call| call.ends_with("_of"));
    let through_fsio = !adaptor
        && names
            .iter()
            .position(|name| name == "fsio")
            .is_some_and(|at| names.get(at + 1).is_some_and(|next| next != "files"));
    let opener = names.len() >= 2 && {
        let owner = &names[names.len() - 2];
        let call = &names[names.len() - 1];
        (owner == "File" && OPENERS.contains(&call.as_str()))
            || (owner == "OpenOptions" && call == "new")
    };
    through_fs || through_fsio || opener
}

impl<'ast> Visit<'ast> for Census {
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

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(callee) = &*call.func
            && reaches_disk(&callee.path)
        {
            self.count += 1;
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        if call.args.is_empty() && PATH_QUERIES.contains(&name.as_str()) {
            self.count += 1;
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

/// The count over one source text; an unparseable file counts nothing.
fn census(source: &str) -> usize {
    let mut census = Census::default();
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
        let krate = entry.expect("a crate").path();
        if krate.ends_with(SEAM) {
            continue;
        }
        let src = krate.join("src");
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
fn each_direct_disk_reach_is_counted_and_the_seam_and_test_code_are_not() {
    let source = r#"
        use std::fs;
        fn reads(path: &Path, files: &dyn Files) -> u8 {
            // std::fs::read(path) in a comment is not a call
            let _ = "std::fs::write(x)";
            let _ = std::fs::read(path);
            let _ = fs::write(path, b"x");
            let _ = compio::fs::File::open(path);
            let _ = crate::fsio::stream::lines(path);
            let _ = crate::fsio::stream::lines_of(files.open(path).unwrap());
            let _ = crate::fsio::files::Disk.open(path);
            let _ = File::create(path);
            let _ = OpenOptions::new();
            let _ = path.is_file();
            let _ = files.exists(path);
            let _ = crate::config::fs_name(path);
            0
        }
        #[cfg(test)]
        mod tests { fn t(p: &Path) { let _ = std::fs::read(p); let _ = p.exists(); } }
        #[test]
        fn alone() { let _ = std::fs::remove_file("x"); }
    "#;
    assert_eq!(
        census(source),
        7,
        "std::fs, fs::, compio::fs, fsio::stream, File::create, OpenOptions::new and \
         Path::is_file; never the seam's `files`, its argument-taking `exists`, a \
         reader adaptor over what the seam opened, a lookalike name, a comment, a string or \
         test code"
    );
}

#[test]
fn direct_disk_reach_only_ratchets_down() {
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
        "production code reached the disk around the run's filesystem ({grown:?}); \
         read and write through `Files` (rules/rust/boundaries.md, the filesystem seam)"
    );
    assert_eq!(
        measured, committed,
        "a count went down: commit {BASELINE} as\n{rendered}so the ratchet holds the gain"
    );
}
