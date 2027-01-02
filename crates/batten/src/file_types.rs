//! The file types a path is, by ripgrep's own type table (task #49).
//!
//! A GENERIC FACT. The engine reports the type names ripgrep's table gives a
//! file name and never compares one: what a type means — which document
//! governs it, which gate reads it — is a policy module's decision, declared by
//! the repository. So the engine knows no language, and a type a repository
//! adds is a row, not a release.
//!
//! The table is `ignore`'s `default_types`, compiled the way ripgrep compiles
//! it (`ignore` 0.4.35 `types.rs` `TypesBuilder::build`): each glob with
//! `literal_separator(true)`, matched against the FILE NAME only. One
//! difference, on purpose: ripgrep answers the last matching glob, which is
//! the right answer for selecting files to search, and this answers EVERY
//! type whose globs match — a `.h` file is `c` and `cpp` alike, and a gate
//! over either must see it.

use std::path::Path;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

/// ripgrep's type table compiled into one glob set; a match's index names its
/// type.
#[derive(Debug, Clone)]
pub struct Table {
    set: GlobSet,
    names: Vec<String>,
    /// Each glob as written, at the same index as its name in `names`.
    globs: Vec<String>,
}

impl Table {
    /// ripgrep's default type table.
    ///
    /// # Errors
    ///
    /// A default glob did not compile: a defect in the pinned table, reported
    /// rather than answered as "no types".
    pub fn defaults() -> Result<Self, globset::Error> {
        let mut builder = ignore::types::TypesBuilder::new();
        builder.add_defaults();
        let mut set = GlobSetBuilder::new();
        let mut names = Vec::new();
        let mut globs = Vec::new();
        for definition in builder.definitions() {
            for glob in definition.globs() {
                set.add(GlobBuilder::new(glob).literal_separator(true).build()?);
                names.push(definition.name().to_owned());
                globs.push(glob.clone());
            }
        }
        Ok(Self {
            set: set.build()?,
            names,
            globs,
        })
    }

    /// The file-name globs of the type `name`, as ripgrep's table writes them;
    /// empty for a name the table does not know.
    #[must_use]
    pub fn globs(&self, name: &str) -> Vec<&str> {
        self.names
            .iter()
            .zip(&self.globs)
            .filter(|(each, _)| *each == name)
            .map(|(_, glob)| glob.as_str())
            .collect()
    }

    /// Every type whose globs match `path`'s file name, sorted, each once.
    /// Empty for a path with no file name and for a name no type claims.
    #[must_use]
    pub fn of(&self, path: &Path) -> Vec<String> {
        let Some(name) = path.file_name() else {
            return Vec::new();
        };
        let mut types: Vec<String> = self
            .set
            .matches(name)
            .into_iter()
            .filter_map(|index| self.names.get(index).cloned())
            .collect();
        types.sort();
        types.dedup();
        types
    }
}

#[cfg(test)]
mod tests {
    use super::Table;
    use std::path::Path;

    /// Fails by: the reported types narrowed to ripgrep's single last match,
    /// or a glob compiled without `literal_separator`.
    #[test]
    fn a_path_is_every_type_its_file_name_matches() -> Result<(), globset::Error> {
        let table = Table::defaults()?;
        assert_eq!(table.of(Path::new("crates/batten/src/hook.rs")), ["rust"]);
        assert_eq!(table.of(Path::new("policy/a.rego")), ["rego"]);
        // ripgrep answers one; a header is both, and both are reported.
        let header = table.of(Path::new("include/a.h"));
        assert!(
            header.contains(&"c".to_owned()) && header.contains(&"cpp".to_owned()),
            "{header:?}"
        );
        Ok(())
    }

    /// Fails by: the whole path matched rather than its file name.
    #[test]
    fn the_file_name_alone_decides_never_a_directory() -> Result<(), globset::Error> {
        let table = Table::defaults()?;
        // A directory named like a type does not make its files that type.
        assert!(table.of(Path::new("src.rs/notes")).is_empty());
        assert!(table.of(Path::new("")).is_empty());
        assert!(table.of(Path::new("a.unknown-extension")).is_empty());
        Ok(())
    }
}
