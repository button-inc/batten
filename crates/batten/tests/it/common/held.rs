//! What a case does to its [`Held`] tree, spelled as it was over a scratch
//! directory (CLOUD-2904 AU31): `fs::write` becomes [`write`],
//! `rules::run_static` becomes [`run_static`], `policy::load` becomes [`load`],
//! and nothing else in the case moves. One redirect recipe carries a suite.
//!
//! A [`Place`] is never a `Path`, so a call left on `std::fs` does not compile:
//! an in-memory path cannot reach the host's disk by a site the recipe missed.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use batten::config_model::{DeclaredVerdict, Provision, Rule};
use batten::fsio::files::{Files, FilesAt as _};
use batten::policy::{Bundle, Census, ModuleChecks, Vocabulary};

use super::Held;

/// One path of a held tree, with the filesystem that holds it.
#[derive(Clone)]
pub(crate) struct Place {
    files: Arc<dyn Files>,
    at: PathBuf,
}

impl Place {
    pub(crate) fn join(&self, relative: impl AsRef<Path>) -> Self {
        Self {
            files: Arc::clone(&self.files),
            at: self.at.join(relative),
        }
    }

    pub(crate) fn parent(&self) -> Option<Self> {
        self.at.parent().map(|parent| Self {
            files: Arc::clone(&self.files),
            at: parent.to_path_buf(),
        })
    }

    pub(crate) fn exists(&self) -> bool {
        self.files.exists(&self.at)
    }

    pub(crate) fn is_file(&self) -> bool {
        self.files.is_file(&self.at)
    }

    pub(crate) fn is_dir(&self) -> bool {
        self.files.is_dir(&self.at)
    }
}

/// What names a place: a [`Place`], or the tree itself for its root.
pub(crate) trait Somewhere {
    fn place(&self) -> Place;
}

impl Somewhere for Place {
    fn place(&self) -> Place {
        self.clone()
    }
}

impl Somewhere for Held {
    fn place(&self) -> Place {
        Place {
            files: self.run.shared_files(),
            at: self.dir.clone(),
        }
    }
}

impl<T: Somewhere + ?Sized> Somewhere for &T {
    fn place(&self) -> Place {
        (**self).place()
    }
}

impl Held {
    /// The place `relative` names in the tree.
    pub(crate) fn join(&self, relative: impl AsRef<Path>) -> Place {
        self.place().join(relative)
    }

    /// Every verdict the tree's own modules raise, as
    /// [`super::verdicts_in`] answers for a directory.
    pub(crate) fn verdicts(&self) -> Vec<DeclaredVerdict> {
        let files = self.run.files();
        let listed = batten::git::tree_files_in(&self.run.env(), files, &self.dir)
            .expect("the held tree is walkable");
        super::verdicts_raised_in(
            listed
                .iter()
                .filter(|path| Path::new(path).extension().is_some_and(|ext| ext == "rego"))
                .filter_map(|path| files.source_text_at(self.dir.join(path)).ok()),
        )
    }
}

/// `std::fs::write`, into the tree: a missing parent is refused as there.
pub(crate) fn write(at: impl Somewhere, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let at = at.place();
    at.files.write_at(&at.at, contents)
}

/// `std::fs::create_dir_all`, in the tree.
pub(crate) fn create_dir_all(at: impl Somewhere) -> io::Result<()> {
    let at = at.place();
    at.files.create_dir_all(&at.at)
}

/// `std::fs::read_to_string`, from the tree.
pub(crate) fn read_to_string(at: impl Somewhere) -> io::Result<String> {
    let at = at.place();
    at.files.source_text(&at.at)
}

/// `std::fs::remove_file`, in the tree.
pub(crate) fn remove_file(at: impl Somewhere) -> io::Result<()> {
    let at = at.place();
    at.files.remove_file(&at.at)
}

/// `std::fs::remove_dir_all`, in the tree.
pub(crate) fn remove_dir_all(at: impl Somewhere) -> io::Result<()> {
    let at = at.place();
    at.files.remove_dir_all(&at.at)
}

/// `std::fs::copy` of a file this repository commits, into the tree.
pub(crate) fn copy(committed: impl AsRef<Path>, to: impl Somewhere) -> io::Result<()> {
    write(to, batten::fsio::stream::source_text(committed)?)
}

/// An empty tree, as [`super::scratch`] makes a directory.
pub(crate) fn scratch(name: &str) -> Held {
    Held::named(name)
}

/// [`Held::verdicts`], spelled as [`super::verdicts_in`].
pub(crate) fn verdicts_in(root: &Held) -> Vec<DeclaredVerdict> {
    root.verdicts()
}

/// `common::write` into the tree, the parents made.
pub(crate) fn put(root: &Held, relative: &str, text: &str) {
    root.write(relative, text);
}

/// What the rules are run over: a held tree, or this repository's own checkout
/// where the committed files are the subject. It reads and never writes, so a
/// checkout is not a tree a case can put a file in.
pub(crate) trait Root {
    /// The root, and a run of its own that reads it.
    fn read(&self) -> (batten::run_cache::ParseCache, &Path);
}

impl Root for Held {
    fn read(&self) -> (batten::run_cache::ParseCache, &Path) {
        (self.run.for_one_run(), &self.dir)
    }
}

impl Root for PathBuf {
    fn read(&self) -> (batten::run_cache::ParseCache, &Path) {
        (batten::run_cache::ParseCache::off(), self)
    }
}

/// [`batten::rules::run_static`] over `root`, as a run of its own.
pub(crate) fn run_static(
    rules: &[Rule],
    provisions: &[Provision],
    vocabulary: Vocabulary<'_>,
    root: &(impl Root + ?Sized),
) -> anyhow::Result<batten::rules::Scan> {
    let (run, dir) = root.read();
    batten::rules::run_static(&run, rules, provisions, vocabulary, dir)
}

/// [`batten::rules::run_static_over`] over `root`, as a run of its own.
pub(crate) fn run_static_over(
    rules: &[Rule],
    provisions: &[Provision],
    vocabulary: Vocabulary<'_>,
    root: &(impl Root + ?Sized),
    options: batten::rules::RunOptions<'_>,
) -> anyhow::Result<batten::rules::Scan> {
    let (run, dir) = root.read();
    batten::rules::run_static_over(&run, rules, provisions, vocabulary, dir, options)
}

/// [`batten::rules::run_static`] as the case's own `run`, reading the tree: what
/// the rules count is on `run`, for the case to read.
pub(crate) fn run_static_as(
    run: &batten::run_cache::ParseCache,
    rules: &[Rule],
    provisions: &[Provision],
    vocabulary: Vocabulary<'_>,
    root: &Held,
) -> anyhow::Result<batten::rules::Scan> {
    // A CLONE IS THE SAME RUN: it shares `run`'s counters and memos.
    let run = run.clone().with_files(root.run.shared_files());
    batten::rules::run_static(&run, rules, provisions, vocabulary, &root.dir)
}

/// [`batten::policy::load`] over the tree, as a run of its own.
pub(crate) fn load(
    root: &Held,
    rules: &[Rule],
    vocabulary: Vocabulary<'_>,
    checks: ModuleChecks,
    reference: Option<&str>,
) -> anyhow::Result<Vec<Bundle>> {
    let run = root.run.for_one_run();
    batten::policy::load(
        (
            &run.env(),
            run.memo::<Arc<Census>>(),
            run.stores(),
            run.files(),
        ),
        &root.dir,
        rules,
        vocabulary,
        checks,
        reference,
    )
}
