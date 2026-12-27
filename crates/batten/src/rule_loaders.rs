//! Each host's native rule loader, rendered from batten's own frontmatter
//! (task #49, step 7).
//!
//! A document says what it governs once, in its `batten.governs` frontmatter:
//! file `types` (ripgrep's names) and repository `paths` (globs). Batten
//! renders that one declaration into the loader each host reads, so no host's
//! format is a second authority a person keeps in step by hand:
//!
//! | host        | file                                          | scope key               |
//! | ----------- | --------------------------------------------- | ----------------------- |
//! | Claude Code | `.claude/rules/<name>.md`                     | `paths:` list           |
//! | Cursor      | `.cursor/rules/<name>.mdc`                    | `globs:` comma string   |
//! | Copilot     | `.github/instructions/<name>.instructions.md` | `applyTo:` comma string |
//!
//! Each from that host's own documentation: Claude Code reads only `paths` and
//! takes a YAML list; Cursor ignores a plain `.md` under `.cursor/rules` and
//! needs `alwaysApply: false` for `globs` to scope; Copilot separates `applyTo`
//! patterns with commas. Gemini CLI and Codex scope by directory alone, so a
//! type glob has no rendering there: on those hosts, and on every host, the
//! read-first refusal at the hook is what holds.
//!
//! A type becomes `**/<glob>` for each of its ripgrep globs, because ripgrep
//! matches a type against the file NAME at any depth. A document governing
//! nothing renders nothing. Every rendered file carries [`MARKER`], so a loader
//! batten wrote and no document derives any more is found and removed, and a
//! hand-written file beside them is never touched.

use std::io;
use std::path::Path;

use crate::config_model::Harness;
use crate::fsio::files::Files;

/// The line every rendered loader carries, naming the document it came from.
pub const MARKER: &str = "<!-- batten: rendered from ";

/// The hosts with a glob-scoped loader, each rendered for every document.
const HOSTS: [Harness; 3] = [Harness::ClaudeCode, Harness::Cursor, Harness::CopilotCli];

/// The directories rendered loaders live in, one per host in [`HOSTS`].
pub const LOADER_DIRS: [&str; 3] = [".claude/rules", ".cursor/rules", ".github/instructions"];

/// What a document governs, from its `batten.governs` frontmatter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Governs {
    /// ripgrep type names.
    pub types: Vec<String>,
    /// Repository-relative globs.
    pub paths: Vec<String>,
}

impl Governs {
    /// The `batten.governs` block of a parsed frontmatter, or `None` where the
    /// document declares none. A non-string entry is dropped, never guessed.
    #[must_use]
    pub fn from_frontmatter(block: &batten_facts::json::Value) -> Option<Self> {
        let governs = block.get("batten")?.get("governs")?;
        let strings = |key: &str| {
            governs
                .get(key)
                .and_then(batten_facts::json::Value::as_array)
                .map_or_else(Vec::new, |items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
        };
        Some(Self {
            types: strings("types"),
            paths: strings("paths"),
        })
    }

    /// Every glob this declaration scopes to, sorted, each once — the files
    /// the read-first rule says it governs: a file is governed when it is one
    /// of the `types` AND under one of the `paths`, an empty list matching
    /// everything. A host's patterns are alternatives, so the conjunction is
    /// built into each pattern:
    ///
    /// - types alone: `**/<glob>` per ripgrep glob of each type;
    /// - paths alone: the paths as written;
    /// - both: a directory path (`dir/**`) once per type glob,
    ///   `dir/**/<glob>`; a file path only where its own name is one of the
    ///   types, and dropped where it is not, because the rule governs nothing
    ///   there.
    ///
    /// An unknown type contributes no glob.
    #[must_use]
    pub fn globs(&self, table: &crate::file_types::Table) -> Vec<String> {
        let type_globs: Vec<&str> = self
            .types
            .iter()
            .flat_map(|name| table.globs(name))
            .collect();
        let mut globs: Vec<String> = if self.paths.is_empty() {
            type_globs.iter().map(|glob| format!("**/{glob}")).collect()
        } else if self.types.is_empty() {
            self.paths.clone()
        } else {
            self.paths
                .iter()
                .flat_map(|path| self.narrowed(path, &type_globs, table))
                .collect()
        };
        globs.sort();
        globs.dedup();
        globs
    }

    /// `path` narrowed to the declared types: see [`Governs::globs`].
    fn narrowed(
        &self,
        path: &str,
        type_globs: &[&str],
        table: &crate::file_types::Table,
    ) -> Vec<String> {
        if let Some(dir) = path.strip_suffix("**") {
            return type_globs
                .iter()
                .map(|glob| format!("{dir}**/{glob}"))
                .collect();
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let types = table.of(Path::new(name));
        if self.types.iter().any(|wanted| types.contains(wanted)) {
            vec![path.to_owned()]
        } else {
            Vec::new()
        }
    }
}

/// One rendered loader: its repository-relative path and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loader {
    /// Where the host reads it, relative to the repository root.
    pub path: String,
    /// The file's whole text.
    pub text: String,
}

/// The loader `harness` reads for `document`, scoped to `globs`; `None` for a
/// host with no glob-scoped loader and for an empty scope.
#[must_use]
pub fn render(harness: Harness, document: &str, globs: &[String]) -> Option<Loader> {
    if globs.is_empty() {
        return None;
    }
    // A leading dot is dropped so a document under `.batten/` renders a
    // visible loader, not a hidden one a host may skip.
    let name = document
        .strip_suffix(".md")
        .unwrap_or(document)
        .trim_start_matches('.')
        .replace('/', "-");
    let (path, head) = match harness {
        Harness::ClaudeCode => {
            let mut list = String::from("paths:\n");
            for glob in globs {
                list.push_str("  - \"");
                list.push_str(glob);
                list.push_str("\"\n");
            }
            (format!(".claude/rules/{name}.md"), list)
        }
        Harness::Cursor => (
            format!(".cursor/rules/{name}.mdc"),
            format!("globs: {}\nalwaysApply: false\n", globs.join(", ")),
        ),
        Harness::CopilotCli => (
            format!(".github/instructions/{name}.instructions.md"),
            format!("applyTo: \"{}\"\n", globs.join(",")),
        ),
        Harness::GeminiCli | Harness::CodexCli | Harness::ExitCode => return None,
    };
    Some(Loader {
        path,
        text: format!(
            "---\n{head}---\n\n{MARKER}{document}; edit that document, then run \
             `batten wiring register --all` -->\n\nRead `{document}` whole before \
             this edit: it governs this file.\n"
        ),
    })
}

/// Where the documents an enabled preset ships are rendered in the
/// repository: `.batten/presets/<preset>/<name>`, beside batten's other
/// committed state, so a row's `frontmatter` column names them like any other
/// document and the read-first rule requires reading them.
pub const PRESET_DOCUMENTS: &str = ".batten/presets";

/// `source` with [`MARKER`] on its own line after its leading frontmatter
/// block, so the block still opens the file (a reader parses only a leading
/// block) and the file reads as batten's to rewrite.
fn marked(source: &str, origin: &str) -> String {
    let marker = format!(
        "{MARKER}{origin}; it is rewritten by `batten wiring register --all`, never edited here -->\n"
    );
    let block_end = source
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---\n"))
        .map(|end| "---\n".len() + end + "\n---\n".len());
    match block_end.and_then(|split| Some((source.get(..split)?, source.get(split..)?))) {
        Some((block, body)) => format!("{block}\n{marker}{body}"),
        None => format!("{marker}\n{source}"),
    }
}

/// The documents every enabled preset ships, each rendered at
/// [`PRESET_DOCUMENTS`]`/<preset>/<name>`; a row naming a preset the catalog
/// does not hold renders nothing (the config load already refused it).
#[must_use]
pub fn preset_documents(rules: &[crate::config_model::Rule]) -> Vec<Loader> {
    let mut presets: Vec<&str> = rules
        .iter()
        .filter_map(|rule| rule.preset.as_deref())
        .collect();
    presets.sort_unstable();
    presets.dedup();
    let mut loaders: Vec<Loader> = presets
        .into_iter()
        .filter_map(crate::preset_catalog::find)
        .flat_map(|manifest| {
            manifest.documents.iter().map(move |document| Loader {
                path: format!("{PRESET_DOCUMENTS}/{}/{}", manifest.name, document.name),
                text: marked(
                    &crate::preset::PresetDocumentExt::text(document, manifest.name),
                    &format!("<preset:{}>/{}", manifest.name, document.name),
                ),
            })
        })
        .collect();
    loaders.sort_by(|a, b| a.path.cmp(&b.path));
    loaders
}

/// Every loader every host reads for `documents` under `root`. A document in
/// `rendered` (a preset's, possibly not yet on disk) is read for its
/// frontmatter from its rendering; any other through `files`. One that will
/// not read, or declares no `batten.governs`, renders nothing.
#[must_use]
pub fn derive(
    files: &dyn Files,
    root: &Path,
    documents: &[String],
    rendered: &[Loader],
    table: &crate::file_types::Table,
) -> Vec<Loader> {
    let mut loaders = Vec::new();
    for document in documents {
        let frontmatter = match rendered.iter().find(|loader| &loader.path == document) {
            Some(loader) => crate::frontmatter::of(loader.text.as_bytes()),
            None => crate::frontmatter::at(files, &root.join(document)),
        };
        let Some(governs) = frontmatter.as_ref().and_then(Governs::from_frontmatter) else {
            continue;
        };
        let globs = governs.globs(table);
        loaders.extend(
            HOSTS
                .iter()
                .filter_map(|host| render(*host, document, &globs)),
        );
    }
    loaders.sort_by(|a, b| a.path.cmp(&b.path));
    loaders
}

/// What bringing the loaders in step with their documents owed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owed {
    /// Loaders missing or differing from their rendering, by path.
    pub written: Vec<String>,
    /// Files batten rendered that no document derives any more, by path.
    pub removed: Vec<String>,
}

impl Owed {
    /// Nothing was owed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.written.is_empty() && self.removed.is_empty()
    }
}

/// Whether the file at `path` is exactly `text`, compared as it streams; a
/// missing or unreadable file is not.
fn holds(files: &dyn Files, path: &Path, text: &str) -> bool {
    let Ok(file) = files.open(path) else {
        return false;
    };
    let mut want = text.as_bytes();
    let mut bytes = io::Read::bytes(file);
    for got in bytes.by_ref() {
        match (got, want.split_first()) {
            (Ok(byte), Some((&expected, rest))) if byte == expected => want = rest,
            _ => return false,
        }
    }
    want.is_empty()
}

/// Whether the file at `path` carries [`MARKER`] at the start of a line, read
/// line by line and stopped at the first hit.
fn rendered(files: &dyn Files, path: &Path) -> bool {
    let Ok(file) = files.open(path) else {
        return false;
    };
    io::BufRead::lines(io::BufReader::new(file))
        .map_while(Result::ok)
        .any(|line| line.starts_with(MARKER))
}

/// Bring `root`'s loaders in step with `loaders` through `files`, or with
/// `check` only answer what that would take. A file in a loader directory is
/// batten's only when it carries [`MARKER`]; any other file there is a
/// person's and is never touched.
///
/// # Errors
///
/// When a loader cannot be written or a stale one removed.
pub fn reconcile(
    files: &dyn Files,
    root: &Path,
    loaders: &[Loader],
    check: bool,
) -> io::Result<Owed> {
    let mut owed = Owed::default();
    for loader in loaders {
        let path = root.join(&loader.path);
        if holds(files, &path, &loader.text) {
            continue;
        }
        owed.written.push(loader.path.clone());
        if !check {
            if let Some(parent) = path.parent() {
                files.create_dir_all(parent)?;
            }
            files.replace(&path, loader.text.as_bytes())?;
        }
    }
    let derived: std::collections::BTreeSet<&str> =
        loaders.iter().map(|loader| loader.path.as_str()).collect();
    // Each preset's directory under PRESET_DOCUMENTS is scanned too, so a
    // document a disabled preset shipped is removed like a stale loader.
    let mut dirs: Vec<String> = LOADER_DIRS.iter().map(|dir| (*dir).to_owned()).collect();
    if let Ok(presets) = files.list(&root.join(PRESET_DOCUMENTS)) {
        dirs.extend(
            presets
                .into_iter()
                .map(|preset| format!("{PRESET_DOCUMENTS}/{preset}")),
        );
    }
    for dir in &dirs {
        let Ok(names) = files.list(&root.join(dir)) else {
            continue;
        };
        for name in names {
            let relative = format!("{dir}/{name}");
            if derived.contains(relative.as_str()) || !rendered(files, &root.join(&relative)) {
                continue;
            }
            if !check {
                files.remove_file(&root.join(&relative))?;
            }
            owed.removed.push(relative);
        }
    }
    Ok(owed)
}

/// The documents every row's `frontmatter` column lists, sorted, each once:
/// the documents a rule already reads for their declaration.
#[must_use]
pub fn documents(rules: &[crate::config_model::Rule]) -> Vec<String> {
    let mut documents: Vec<String> = rules
        .iter()
        .flat_map(|rule| rule.frontmatter.iter().cloned())
        .collect();
    documents.sort();
    documents.dedup();
    documents
}

/// Render the loaders `root`'s committed config derives and bring them in
/// step through `files` — or, with `check`, only answer what is owed.
///
/// # Errors
///
/// The config does not load, ripgrep's table does not compile, or a loader
/// cannot be written or removed.
pub fn owed_at(
    cache: &crate::run_cache::ParseCache,
    files: &dyn Files,
    root: &Path,
    check: bool,
) -> anyhow::Result<Owed> {
    let config = crate::config::load(cache, &root.join(crate::config_model::CONFIG_FILE))?;
    let table = crate::file_types::Table::defaults()?;
    let mut loaders = preset_documents(config.rules());
    let derived = derive(files, root, &documents(config.rules()), &loaders, &table);
    loaders.extend(derived);
    Ok(reconcile(files, root, &loaders, check)?)
}

#[cfg(test)]
mod tests {
    use super::{Governs, Loader, MARKER, Owed, derive, marked, reconcile, render};
    use crate::config_model::Harness;
    use crate::file_types::Table;
    use crate::fsio::files::Files;
    use crate::fsio::memory::Memory;
    use std::path::Path;

    use anyhow::{Context as _, Result};

    /// A fresh in-memory repository at `/repo` holding `documents`.
    fn repo(documents: &[(&str, &str)]) -> Result<Memory> {
        let files = Memory::new();
        for (path, text) in documents {
            let at = Path::new("/repo").join(path);
            files.create_dir_all(at.parent().context("a document sits in a directory")?)?;
            files.replace(&at, text.as_bytes())?;
        }
        Ok(files)
    }

    const RUST: &str = "---\nbatten:\n  governs:\n    types: [rust]\n---\n\n# Rust\n";

    /// Fails by: a type rendered as its bare name, or the paths dropped.
    #[test]
    fn a_type_alone_scopes_to_each_of_its_globs_at_any_depth() -> Result<()> {
        let table = Table::defaults()?;
        let types = Governs {
            types: vec!["rust".to_owned(), "no-such-type".to_owned()],
            paths: Vec::new(),
        };
        assert_eq!(types.globs(&table), ["**/*.rs"]);
        let paths = Governs {
            types: Vec::new(),
            paths: vec!["tool.toml".to_owned(), "tool-tasks/**".to_owned()],
        };
        assert_eq!(paths.globs(&table), ["tool-tasks/**", "tool.toml"]);
        Ok(())
    }

    /// Fails by: types and paths rendered as a union, which loads a
    /// document for files the read-first rule does not say it governs, or a
    /// file path kept whose name is none of the types.
    #[test]
    fn types_and_paths_render_as_their_conjunction() -> Result<()> {
        let table = Table::defaults()?;
        let governs = Governs {
            types: vec!["rust".to_owned(), "toml".to_owned()],
            paths: vec![
                "crates/**/tests/**".to_owned(),
                "clippy.toml".to_owned(),
                "deny*.toml".to_owned(),
                ".config/nextest.json".to_owned(),
            ],
        };
        assert_eq!(
            governs.globs(&table),
            [
                "clippy.toml",
                "crates/**/tests/**/*.rs",
                "crates/**/tests/**/*.toml",
                // ripgrep's `toml` type names the lockfile too.
                "crates/**/tests/**/Cargo.lock",
                "deny*.toml",
            ]
        );
        Ok(())
    }

    /// Fails by: a host's scope key misspelled, a comma list given to Claude
    /// Code, or a loader rendered for a host that scopes by directory alone.
    #[test]
    fn each_host_gets_its_own_documented_scope_key() -> Result<()> {
        let globs = ["**/*.rs".to_owned(), "build.rs".to_owned()];
        let claude = render(Harness::ClaudeCode, "rules/rust.md", &globs).context("rendered")?;
        assert_eq!(claude.path, ".claude/rules/rules-rust.md");
        assert!(
            claude
                .text
                .starts_with("---\npaths:\n  - \"**/*.rs\"\n  - \"build.rs\"\n---\n"),
            "{claude:?}"
        );
        let cursor = render(Harness::Cursor, "rules/rust.md", &globs).context("rendered")?;
        assert_eq!(cursor.path, ".cursor/rules/rules-rust.mdc");
        assert!(
            cursor
                .text
                .starts_with("---\nglobs: **/*.rs, build.rs\nalwaysApply: false\n---\n"),
            "{cursor:?}"
        );
        let copilot = render(Harness::CopilotCli, "rules/rust.md", &globs).context("rendered")?;
        assert_eq!(
            copilot.path,
            ".github/instructions/rules-rust.instructions.md"
        );
        assert!(
            copilot
                .text
                .starts_with("---\napplyTo: \"**/*.rs,build.rs\"\n---\n"),
            "{copilot:?}"
        );
        for loader in [&claude, &cursor, &copilot] {
            assert!(
                loader.text.contains(&format!("{MARKER}rules/rust.md;")),
                "{loader:?}"
            );
        }
        for host in [Harness::GeminiCli, Harness::CodexCli, Harness::ExitCode] {
            assert_eq!(render(host, "rules/rust.md", &globs), None);
        }
        assert_eq!(render(Harness::ClaudeCode, "rules/rust.md", &[]), None);
        Ok(())
    }

    /// Fails by: a document without `batten.governs` rendered, or one host's
    /// loader missing for a governing document.
    #[test]
    fn only_a_governing_document_renders_one_loader_per_host() -> Result<()> {
        let files = repo(&[
            ("rules/rust.md", RUST),
            ("rules/notes.md", "---\ntitle: notes\n---\n\nNo scope.\n"),
            ("rules/bare.md", "# No frontmatter\n"),
        ])?;
        let table = Table::defaults()?;
        let documents = [
            "rules/rust.md",
            "rules/notes.md",
            "rules/bare.md",
            "rules/gone.md",
        ]
        .map(str::to_owned);
        let paths: Vec<String> = derive(&files, Path::new("/repo"), &documents, &[], &table)
            .into_iter()
            .map(|loader| loader.path)
            .collect();
        assert_eq!(
            paths,
            [
                ".claude/rules/rules-rust.md",
                ".cursor/rules/rules-rust.mdc",
                ".github/instructions/rules-rust.instructions.md",
            ]
        );
        Ok(())
    }

    /// Fails by: a hand-written file removed, a stale rendered file kept, a
    /// check that writes, or a second pass that still owes something.
    #[test]
    fn reconcile_writes_what_is_owed_and_removes_only_its_own_stale_files() -> Result<()> {
        let stale = format!("---\nglobs: x\n---\n\n{MARKER}rules/old.md; -->\n");
        let files = repo(&[
            ("rules/rust.md", RUST),
            (
                ".claude/rules/handmade.md",
                "---\npaths:\n  - \"x\"\n---\n\nA person's.\n",
            ),
            (".cursor/rules/old.mdc", &stale),
        ])?;
        let root = Path::new("/repo");
        let table = Table::defaults()?;
        let loaders = derive(&files, root, &["rules/rust.md".to_owned()], &[], &table);

        let checked = reconcile(&files, root, &loaders, true)?;
        assert_eq!(checked.written.len(), 3, "{checked:?}");
        assert_eq!(checked.removed, [".cursor/rules/old.mdc"]);
        assert!(
            files.meta(&root.join(".cursor/rules/old.mdc")).is_ok()
                && files
                    .meta(&root.join(".claude/rules/rules-rust.md"))
                    .is_err(),
            "a check writes nothing"
        );

        assert_eq!(reconcile(&files, root, &loaders, false)?, checked);
        assert!(files.meta(&root.join(".cursor/rules/old.mdc")).is_err());
        assert!(files.meta(&root.join(".claude/rules/handmade.md")).is_ok());
        assert_eq!(reconcile(&files, root, &loaders, true)?, Owed::default());
        Ok(())
    }

    /// A preset's document keeps its frontmatter first, so the read-first rule
    /// and the loaders read its declaration; the marker follows the block.
    ///
    /// Fails by: the marker put before the block (the declaration unread), or
    /// the block's closing line dropped.
    #[test]
    fn a_preset_document_keeps_its_frontmatter_first() {
        let text = marked(RUST, "<preset:p>/rust.md");
        assert!(
            text.starts_with("---\nbatten:\n  governs:\n    types: [rust]\n---\n\n"),
            "{text}"
        );
        assert!(text.lines().any(|line| line.starts_with(MARKER)), "{text}");
        assert!(text.ends_with("# Rust\n"), "{text}");
    }

    /// A document with no frontmatter is still batten's: the marker opens it.
    ///
    /// Fails by: an unmarked rendering, which reconcile would never remove.
    #[test]
    fn a_preset_document_without_a_block_opens_with_the_marker() {
        assert!(marked("# Plain\n", "<preset:p>/plain.md").starts_with(MARKER));
    }

    /// A rendered preset document no enabled preset ships any more is removed;
    /// a person's file beside it is not.
    ///
    /// Fails by: the preset directories left out of the scan (the stale file
    /// kept), or a hand-written file removed.
    #[test]
    fn a_disabled_presets_document_is_removed_and_a_persons_file_kept() -> Result<()> {
        let stale = marked(RUST, "<preset:gone>/rust.md");
        let files = repo(&[
            (".batten/presets/gone/rust.md", &stale),
            (".batten/presets/gone/notes.md", "# mine\n"),
        ])?;
        let root = Path::new("/repo");
        let owed = reconcile(&files, root, &[], false)?;
        assert_eq!(owed.removed, [".batten/presets/gone/rust.md"]);
        assert!(
            files
                .meta(&root.join(".batten/presets/gone/notes.md"))
                .is_ok()
        );
        Ok(())
    }

    /// A preset document not yet on disk still renders its loaders: its
    /// declaration is read from the rendering, not from the tree, and the
    /// loader's name drops the leading dot.
    ///
    /// Fails by: `derive` reading only the tree, so the first run renders the
    /// document but none of its loaders; or a hidden loader file.
    #[test]
    fn a_preset_document_renders_its_loaders_before_it_is_written() -> Result<()> {
        let files = repo(&[])?;
        let path = ".batten/presets/p/rust.md".to_owned();
        let document = Loader {
            path: path.clone(),
            text: marked(RUST, "<preset:p>/rust.md"),
        };
        let loaders = derive(
            &files,
            Path::new("/repo"),
            std::slice::from_ref(&path),
            &[document],
            &Table::defaults()?,
        );
        assert!(
            loaders
                .iter()
                .any(|l| l.path == ".claude/rules/batten-presets-p-rust.md"),
            "{loaders:?}"
        );
        Ok(())
    }
}
