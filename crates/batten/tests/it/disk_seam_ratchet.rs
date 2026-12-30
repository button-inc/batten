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
//!   queries take the path;
//! - `tar`'s own disk methods (`unpack`, `append_dir_all` and their kin);
//! - any of those named rather than called, inside a macro's arguments, or
//!   imported under a spelling the count could not read back (a function by its
//!   bare name, a renamed module, a glob).
//!
//! A count per file, not a clippy ban: `disallowed_methods` is one lint for
//! every banned method, so the excuse a file on the disk by its subject needs
//! would lift the clock, thread and environment bans there too.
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

/// `tar`'s methods that open the host's disk themselves, whatever filesystem
/// the run carries. An archive goes through its entries and `append_data`.
const ARCHIVE_WRITERS: [&str; 7] = [
    "unpack",
    "unpack_in",
    "append_path",
    "append_path_with_name",
    "append_file",
    "append_dir",
    "append_dir_all",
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
    // `Path::exists` named as a function is the query spelled another way.
    let query = names.len() >= 2
        && matches!(names[names.len() - 2].as_str(), "Path" | "PathBuf")
        && PATH_QUERIES.contains(&names[names.len() - 1].as_str());
    through_fs || through_fsio || opener || query
}

/// How many names an import takes out of a filesystem module under a spelling
/// the count above cannot read back: a function by its bare name, the module or
/// an opener renamed, or everything in it. `inside` is whether the tree already
/// sits under `fs`.
fn hidden_imports(tree: &syn::UseTree, inside: bool) -> usize {
    match tree {
        syn::UseTree::Path(path) => hidden_imports(&path.tree, inside || path.ident == "fs"),
        syn::UseTree::Group(group) => group
            .items
            .iter()
            .map(|item| hidden_imports(item, inside))
            .sum(),
        syn::UseTree::Name(name) => usize::from(
            inside
                && name.ident != "self"
                && name
                    .ident
                    .to_string()
                    .starts_with(|first: char| first.is_ascii_lowercase()),
        ),
        syn::UseTree::Rename(rename) => {
            usize::from((inside || rename.ident == "fs") && rename.rename != "_")
        }
        syn::UseTree::Glob(_) => usize::from(inside),
    }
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

    /// A call's callee and a function handed over by name alike.
    fn visit_expr_path(&mut self, named: &'ast syn::ExprPath) {
        if reaches_disk(&named.path) {
            self.count += 1;
        }
        syn::visit::visit_expr_path(self, named);
    }

    /// A macro's arguments, read as the expressions they are up to the first
    /// that is not one (a pattern in `matches!`).
    fn visit_macro(&mut self, called: &'ast syn::Macro) {
        let arguments = called
            .parse_body_with(|input: syn::parse::ParseStream| {
                let mut arguments = Vec::new();
                while let Ok(argument) = input.parse::<syn::Expr>() {
                    arguments.push(argument);
                    if input.parse::<syn::Token![,]>().is_err() {
                        break;
                    }
                }
                while !input.is_empty() {
                    input.step(|cursor| {
                        Ok(((), cursor.token_tree().map_or(*cursor, |(_, rest)| rest)))
                    })?;
                }
                Ok(arguments)
            })
            .unwrap_or_default();
        let mut within = Self::default();
        for argument in &arguments {
            within.visit_expr(argument);
        }
        self.count += within.count;
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if !is_test_item(&item.attrs) {
            self.count += hidden_imports(&item.tree, false);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        if (call.args.is_empty() && PATH_QUERIES.contains(&name.as_str()))
            || ARCHIVE_WRITERS.contains(&name.as_str())
        {
            self.count += 1;
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

/// The count over one source text. A file the parser refuses is a failure,
/// never a zero.
fn census(source: &str) -> usize {
    let mut census = Census::default();
    census.visit_file(&syn::parse_file(source).expect("a source parses"));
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
            let _ = crate::fsio::disk::Disk.open(path);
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
        8,
        "std::fs, fs::, compio::fs, fsio::stream, `Disk` named outright, File::create, OpenOptions::new and \
         Path::is_file; never the seam's `files`, its argument-taking `exists`, a \
         reader adaptor over what the seam opened, a lookalike name, a comment, a string or \
         test code"
    );
}

/// Fails by: a disk reach the call count cannot read back passing unseen.
#[test]
fn a_reach_by_another_spelling_is_counted() {
    let spellings = [
        ("use std::fs as disk;", 1),
        ("use std::fs::{self, read_dir, File};", 1),
        ("use std::{fs::{write as put}, io};", 1),
        ("use std::fs::*;", 1),
        ("use std::fs::{File, Metadata};", 0),
        ("use std::os::unix::fs::MetadataExt as _;", 0),
        ("#[cfg(test)] use std::fs::write;", 0),
        (
            "fn f(p: &[PathBuf]) { p.iter().map(std::fs::read_dir); }",
            1,
        ),
        ("fn f(p: &[PathBuf]) { p.iter().any(Path::exists); }", 1),
        ("fn f(p: &Path) { assert!(p.exists(), \"{}\", 1); }", 1),
        (
            "fn f(p: &Path) { matches!(std::fs::metadata(p), Ok(m) if m.len() > 0); }",
            1,
        ),
        (
            "fn f(files: &dyn Files, p: &Path) { assert!(files.exists(p)); }",
            0,
        ),
        ("fn f(a: &mut Archive, p: &Path) { a.unpack(p); }", 1),
        (
            "fn f(b: &mut Builder, p: &Path) { b.append_dir_all(\".\", p); }",
            1,
        ),
        (
            "fn f(b: &mut Builder, h: &Header) { b.append_data(h, \"a\", X); }",
            0,
        ),
    ];
    // EVERY SPELLING IN ONE COMPARISON, so one wrong count hides no other.
    let counted = spellings.map(|(source, _)| (source, census(source)));
    assert_eq!(counted, spellings);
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
