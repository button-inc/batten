//! A codemod recipe is a FILE, in any data language batten reads (CLOUD-3135).
//!
//! A recipe is a file the repository owns, named to `codemod file` (batten's
//! own are under `crates/batten-codemods/recipes/`), as `.toml`, `.yaml`,
//! `.json`, `.json5` or `.pkl`: the extension says how to parse it
//! ([`Format::for_path`]), and the parsed document is read into [`Recipe`],
//! whose derived schema `mise run schema` commits as `schema/codemod.schema.json`.
//! A preset does not yet ship recipes; the preset catalog embeds modules only.
//! An unknown field or an unknown primitive is a refusal naming the file,
//! never a partial rewrite. A recipe carries its own decoy fixtures, so every
//! recipe in the preset table is tested by construction.

use crate::facts::{Format, Look};

/// The version of the recipe schema this engine reads. A breaking change to
/// [`Recipe`] bumps the major, so every recipe written against the old shape
/// is refused by name rather than misread.
pub const RECIPE_SCHEMA: semver::Version = semver::Version::new(1, 1, 0);

/// One codemod recipe, as its file declares it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The recipe schema this file was written against, as a semver
    /// requirement (`^1.0`): checked against [`RECIPE_SCHEMA`] before any
    /// step runs.
    pub requires: String,
    /// The move, in one line.
    pub summary: String,
    /// The edition the files it rewrites parse under.
    pub edition: RecipeEdition,
    /// Path suffixes it never rewrites; one ending `/` names a directory.
    #[serde(default)]
    pub skip: Vec<String>,
    /// The rewrites, applied in order to each file.
    pub steps: Vec<Step>,
    /// Decoy fixtures: each `before` must rewrite to exactly its `after`.
    #[serde(default)]
    pub fixtures: Vec<Fixture>,
}

/// The Rust edition a recipe's files parse under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
pub enum RecipeEdition {
    /// Rust 2021.
    #[serde(rename = "2021")]
    E2021,
    /// Rust 2024.
    #[serde(rename = "2024")]
    E2024,
}

impl RecipeEdition {
    const fn edition(self) -> crate::codemod::Edition {
        match self {
            RecipeEdition::E2021 => crate::codemod::Edition::E2021,
            RecipeEdition::E2024 => crate::codemod::Edition::E2024,
        }
    }
}

/// One rewrite: a named primitive and its arguments.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "primitive", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Step {
    /// A path, respelled wherever its tokens appear, macro arguments included.
    RewriteTokenPaths {
        /// The path as written (`a::b`).
        from: String,
        /// Its replacement.
        to: String,
    },
    /// One identifier token, respelled wherever it appears.
    RewriteIdentTokens {
        /// The identifier.
        from: String,
        /// Its replacement.
        to: String,
    },
    /// A spawn of `program` whose chain opens with `method`, redirected to `to`.
    RedirectSpawns {
        /// The program's literal name.
        program: String,
        /// The chain's first method (`args`).
        method: String,
        /// The function the head becomes.
        to: String,
    },
    /// Each one-argument `Command::new(ARG)` whose argument a rule spells,
    /// respelled to that rule's template (`$ARG` the argument as written).
    RespellConstructors {
        /// The rules, first match wins; an argument none names is kept.
        rules: Vec<ConstructorRule>,
    },
    /// Every `#[expect(<lint>)]`, wherever it sits.
    DropExpects {
        /// The lint (`clippy::disallowed_types`).
        lint: String,
    },
    /// Every `#[expect(<lint>)]` whose owner no longer spells `needle`.
    DropExpectsWithout {
        /// The lint.
        lint: String,
        /// The spelling that keeps a waiver alive.
        needle: String,
    },
}

/// One constructor argument, as spelled with whitespace removed, and its
/// replacement.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConstructorRule {
    /// The argument's spelling, whitespace removed.
    pub arg: String,
    /// The whole call's replacement; `$ARG` is the argument as written.
    pub to: String,
}

/// A decoy fixture: `before` rewrites to exactly `after`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    /// The source handed to the recipe.
    pub before: String,
    /// What it must become, byte for byte.
    pub after: String,
}

/// Why a recipe file is not a recipe.
#[derive(Debug, PartialEq, Eq)]
pub enum NotARecipe {
    /// The extension names no format batten reads.
    UnknownFormat,
    /// The file did not parse in the format its extension names.
    Unparsed,
    /// It parsed, and is not the shape `schema/codemod.schema.json` declares.
    Schema(String),
    /// Its `requires` is no semver requirement, or one [`RECIPE_SCHEMA`]
    /// does not meet.
    Version(String),
}

/// Read the recipe in `text`, in the format `path`'s extension names.
///
/// # Errors
///
/// [`NotARecipe`]: an unknown extension, a parse failure, or a document that
/// is not a [`Recipe`].
pub fn parse(path: &str, text: &str) -> Result<Recipe, NotARecipe> {
    let format = Format::for_path(path).ok_or(NotARecipe::UnknownFormat)?;
    let Look::Is(node) = format.read(text) else {
        return Err(NotARecipe::Unparsed);
    };
    let recipe: Recipe = batten_facts::json::from_value(node.to_json())
        .map_err(|err| NotARecipe::Schema(err.to_string()))?;
    let wanted = semver::VersionReq::parse(&recipe.requires)
        .map_err(|err| NotARecipe::Version(format!("{}: {err}", recipe.requires)))?;
    if !wanted.matches(&RECIPE_SCHEMA) {
        return Err(NotARecipe::Version(format!(
            "requires {wanted}, this engine reads {RECIPE_SCHEMA}"
        )));
    }
    Ok(recipe)
}

/// The recipe applied to one file's `source`.
///
/// # Errors
///
/// [`crate::codemod::CouldNotLook`] when `source` does not parse.
pub fn apply(recipe: &Recipe, source: &str) -> Result<String, crate::codemod::CouldNotLook> {
    let edition = recipe.edition.edition();
    let mut text = source.to_owned();
    for step in &recipe.steps {
        text = match step {
            Step::RewriteTokenPaths { from, to } => {
                crate::codemod::rewrite_token_paths(&text, edition, from, to)?
            }
            Step::RewriteIdentTokens { from, to } => {
                crate::codemod::rewrite_ident_tokens(&text, edition, from, to)?
            }
            Step::RedirectSpawns {
                program,
                method,
                to,
            } => crate::codemod::redirect_spawns(&text, edition, (program, method), to)?,
            Step::RespellConstructors { rules } => {
                let rules: Vec<(String, String)> = rules
                    .iter()
                    .map(|rule| (rule.arg.clone(), rule.to.clone()))
                    .collect();
                crate::codemod::respell_constructors(&text, edition, &rules)?
            }
            Step::DropExpects { lint } => crate::codemod::drop_expects(&text, edition, lint)?,
            Step::DropExpectsWithout { lint, needle } => {
                crate::codemod::drop_expects_without(&text, edition, lint, needle)?
            }
        };
    }
    Ok(text)
}

/// Whether `path` is one the recipe skips.
#[must_use]
pub fn skips(recipe: &Recipe, path: &str) -> bool {
    recipe.skip.iter().any(|suffix| {
        if suffix.ends_with('/') {
            path.contains(suffix.as_str())
        } else {
            path.ends_with(suffix.as_str())
        }
    })
}

/// The schema every recipe file is read against, as `schema-check` diffs it.
///
/// # Errors
///
/// When the schema cannot be serialized.
pub fn schema() -> anyhow::Result<String> {
    Ok(batten_facts::json::to_string_pretty(
        &schemars::schema_for!(Recipe),
    )?)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test's setup panics on failure")]
mod tests {
    use super::*;

    const TOML: &str = r#"
requires = "^1.0"
summary = "a path respelled"
edition = "2024"
steps = [{ primitive = "rewrite-token-paths", from = "a::host", to = "z::host" }]
fixtures = [{ before = "fn f() { assert!(a::host::v()); }\n", after = "fn f() { assert!(z::host::v()); }\n" }]
"#;

    /// One recipe, three languages, one value: the extension picks the
    /// parser and the schema reads them alike. Fails by: a format arm that
    /// reads a different shape, or the extension ignored.
    #[test]
    fn a_recipe_reads_the_same_in_every_language() {
        let toml = parse("r.toml", TOML).expect("toml");
        let json = parse(
            "r.json",
            r#"{"requires":"^1.0","summary":"a path respelled","edition":"2024","steps":[{"primitive":"rewrite-token-paths","from":"a::host","to":"z::host"}],"fixtures":[{"before":"fn f() { assert!(a::host::v()); }\n","after":"fn f() { assert!(z::host::v()); }\n"}]}"#,
        )
        .expect("json");
        let yaml = parse(
            "r.yaml",
            "requires: \"^1.0\"\nsummary: a path respelled\nedition: \"2024\"\nsteps:\n  - primitive: rewrite-token-paths\n    from: a::host\n    to: z::host\nfixtures:\n  - before: \"fn f() { assert!(a::host::v()); }\\n\"\n    after: \"fn f() { assert!(z::host::v()); }\\n\"\n",
        )
        .expect("yaml");
        assert_eq!(toml, json);
        assert_eq!(toml, yaml);
    }

    /// An unknown primitive, an unknown field and an unknown extension are
    /// each refused. Fails by: `deny_unknown_fields` or the tag dropped.
    #[test]
    fn a_misspelled_recipe_is_refused_by_the_schema() {
        let unknown = TOML.replace("rewrite-token-paths", "rewrite-everything");
        assert!(matches!(
            parse("r.toml", &unknown),
            Err(NotARecipe::Schema(_))
        ));
        let extra = format!("{TOML}\nunsafe = true\n");
        assert!(matches!(
            parse("r.toml", &extra),
            Err(NotARecipe::Schema(_))
        ));
        assert_eq!(parse("r.txt", TOML), Err(NotARecipe::UnknownFormat));
    }

    /// A recipe written against another major of the schema is refused by
    /// name, as is a requirement that is not semver. Fails by: the version
    /// check dropped (a stale recipe misread), or inverted (every recipe
    /// refused).
    #[test]
    fn a_recipe_for_another_schema_major_is_refused() {
        let future = TOML.replace("^1.0", "^2.0");
        assert!(matches!(
            parse("r.toml", &future),
            Err(NotARecipe::Version(_))
        ));
        let garbled = TOML.replace("^1.0", "one point oh");
        assert!(matches!(
            parse("r.toml", &garbled),
            Err(NotARecipe::Version(_))
        ));
        assert!(parse("r.toml", TOML).is_ok());
    }

    /// A recipe's own fixtures hold. Fails by: a step applied to the wrong
    /// text, or steps reordered.
    #[test]
    fn a_recipe_rewrites_its_fixtures_exactly() {
        let recipe = parse("r.toml", TOML).expect("parses");
        for fixture in &recipe.fixtures {
            assert_eq!(
                apply(&recipe, &fixture.before).expect("parses"),
                fixture.after
            );
        }
    }
}
