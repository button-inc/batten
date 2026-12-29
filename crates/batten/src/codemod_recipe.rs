//! A codemod recipe is a FILE, in any data language batten reads (CLOUD-3135).
//!
//! A recipe is a file the repository owns, named to `codemod file` (batten's
//! own are under `crates/batten-codemods/recipes/`), as `.toml`, `.yaml`,
//! `.json`, `.json5` or `.pkl`: the extension says how to parse it
//! ([`Format::for_path`]), and the parsed document is read into [`Recipe`],
//! whose derived schema `mise run schema` commits as `schema/codemod.schema.json`.
//! A recipe reaches a repository two ways: a preset ships it
//! ([`crate::preset_catalog::Manifest::codemods`]), available once the preset
//! is enabled, or a `[[codemod]]` row declares one of the repository's own.
//! `batten codemod list` and `doctor` dry-run every available recipe;
//! `batten codemod run` applies one ([`run`]), lazily.
//! An unknown field or an unknown primitive is a refusal naming the file,
//! never a partial rewrite. A recipe carries its own decoy fixtures, so every
//! recipe in the preset table is tested by construction.

use std::path::Path;

use crate::facts::Format;

/// One recipe available to a repository, by the name `codemod run` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Available {
    /// `<preset>/<name>` for a preset's, the row's name for a `[[codemod]]`.
    pub name: String,
    /// The file name its format is read from.
    pub file: String,
    /// The recipe's text, or `None` when a `[[codemod]]` row's file could not
    /// be read (named, never silently dropped).
    pub text: Option<String>,
}

/// Every recipe `config` makes available under `root`: each enabled preset's
/// (a preset is enabled when a rule row names it), then each `[[codemod]]`
/// row's file.
#[must_use]
pub fn available(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    config: &crate::config_model::Config,
) -> Vec<Available> {
    let mut enabled: Vec<&str> = config
        .rules()
        .iter()
        .filter_map(|rule| rule.preset.as_deref())
        .collect();
    enabled.sort_unstable();
    enabled.dedup();
    let shipped = enabled
        .into_iter()
        .filter_map(crate::preset_catalog::find)
        .flat_map(|manifest| {
            manifest.codemods.iter().map(move |codemod| Available {
                name: format!("{}/{}", manifest.name, codemod.name),
                file: codemod.file.to_owned(),
                text: Some(codemod.source.to_owned()),
            })
        });
    let declared = config.codemods().iter().map(|row| Available {
        name: row.name.clone(),
        file: row.file.clone(),
        text: files.source_text(&root.join(&row.file)).ok(),
    });
    shipped.chain(declared).collect()
}

/// The version of the recipe schema this engine reads. A breaking change to
/// [`Recipe`] bumps the major, so every recipe written against the old shape
/// is refused by name rather than misread.
pub const RECIPE_SCHEMA: semver::Version = semver::Version::new(1, 29, 0);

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
    /// A fixture is applied with the first `bases` rule's base.
    #[serde(default)]
    pub fixtures: Vec<Fixture>,
    /// Whole-tree transforms, applied after `steps` (schema 1.2): each reads
    /// every `.rs` file and `Cargo.toml` of the tree at once, because what it
    /// moves spans files (a shim's users, a module's children, an impl's
    /// layer). A tree recipe is eager by construction; a recipe with only
    /// `steps` never is.
    #[serde(default)]
    pub tree: Vec<TreeStep>,
    /// How `{base}` in a step's strings is spelled per file (schema 1.2): the
    /// first rule whose `under` the file's path starts with. A file no rule
    /// covers is skipped when any step names `{base}`.
    #[serde(default)]
    pub bases: Vec<BaseRule>,
    /// The path prefixes the recipe covers (schema 1.2): a file under none is
    /// skipped. Empty covers the whole tree. A migration is written for the
    /// crates it moved, so a tool or crate it never reached is out of scope,
    /// not a pending site.
    #[serde(default)]
    pub roots: Vec<String>,
}

/// One whole-tree transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "primitive", rename_all = "kebab-case", deny_unknown_fields)]
pub enum TreeStep {
    /// A path through a `pub use crate::…` below a crate root names the
    /// item's home, and the shim goes private (CLOUD-2793).
    RespellThroughShims,
    /// A module file that is nothing but inline modules becomes one file per
    /// module, paths unchanged (CLOUD-2793).
    SplitInlineModules,
    /// An inherent impl in a higher layer than its type becomes that layer's
    /// extension trait, per package (CLOUD-2793).
    ImplToExtensionTrait,
}

/// The tree transforms over `files` and `manifests`, in order; each reads the
/// tree as the one before left it. Returns every file whose text changed.
#[must_use]
pub fn apply_tree(
    steps: &[TreeStep],
    files: &std::collections::BTreeMap<String, String>,
    manifests: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    let mut current = files.clone();
    let mut changed = std::collections::BTreeMap::new();
    for step in steps {
        let moved = match step {
            TreeStep::RespellThroughShims => {
                crate::item_index::respell_through_shims(&current, manifests)
            }
            TreeStep::SplitInlineModules => crate::module_graph::split_inline_modules(&current),
            TreeStep::ImplToExtensionTrait => {
                let mut moved = std::collections::BTreeMap::new();
                for (path, text) in manifests {
                    let (Some(dir), Some(name)) =
                        (path.strip_suffix("Cargo.toml"), package_name(text))
                    else {
                        continue;
                    };
                    let now: std::collections::BTreeMap<String, String> = current
                        .iter()
                        .map(|(key, text)| (key.clone(), moved.get(key).unwrap_or(text).clone()))
                        .collect();
                    moved.extend(crate::module_graph::impls_to_extension_traits(
                        &format!("{dir}src"),
                        &name.replace('-', "_"),
                        &now,
                    ));
                }
                moved
            }
        };
        current.extend(moved.clone());
        changed.extend(moved);
    }
    changed.retain(|path, text| files.get(path) != Some(text));
    changed
}

/// The `name` of a manifest's `[package]` table, read from its lines.
fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package && let Some(value) = line.strip_prefix("name") {
            let value = value.trim_start().strip_prefix('=')?.trim();
            return Some(value.trim_matches('"').to_owned());
        }
    }
    None
}

/// One `{base}` spelling, for the files under one path prefix.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BaseRule {
    /// The path prefix, relative to the repository root.
    pub under: String,
    /// What `{base}` becomes there (`crate`, `batten`).
    pub base: String,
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
        /// Only inside these functions, when any are named.
        #[serde(default)]
        within: Vec<String>,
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
    /// Every `.from(..)` method call renamed `.to(..)`.
    RenameMethodCalls {
        /// The method's current name.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Every call of a function any `from` path names, called as `to` instead.
    RedirectCalls {
        /// The paths, as written (`std::env::temp_dir`, `env::temp_dir`).
        from: Vec<String>,
        /// The function the calls become.
        to: String,
        /// Only inside functions of these names; every function when empty.
        #[serde(default)]
        within: Vec<String>,
    },
    /// The parameter `first` of each of `functions` joins the tuple parameter
    /// right after it, `(first, a, b): (F, A, B)`, and each call's argument in
    /// its place joins the tuple literal after it (schema 1.18): a value
    /// threaded beside one a function already takes paired.
    JoinTupleArgument {
        /// The functions, by name.
        functions: Vec<String>,
        /// The parameter that joins the tuple, by its pattern.
        first: String,
        /// Its position at a call, for a file holding no definition. Absent,
        /// such a file is left.
        #[serde(default)]
        at: Option<usize>,
    },
    /// The initializer of each `let <name> = <expr>;` spelled `from`,
    /// whitespace aside, becomes `to` (schema 1.21): copies of a block
    /// extracted into a helper, respelled as its call.
    ReplaceLetInitializer {
        /// The binding, by name.
        name: String,
        /// The expression replaced, as written.
        from: String,
        /// What it becomes.
        to: String,
        /// Only inside functions of these names; every function when empty.
        #[serde(default)]
        within: Vec<String>,
    },
    /// Every expression written `from`, whitespace aside, becomes `to` (schema
    /// 1.24), a macro's arguments included: a private field's reads respelled
    /// as the method answering them.
    RespellExpression {
        /// The expression replaced, as written.
        from: String,
        /// What it becomes.
        to: String,
        /// Only inside functions of these names; every function when empty.
        #[serde(default)]
        within: Vec<String>,
    },
    /// Each field access `<receiver>.<field>`, for a field in `fields`, reads
    /// through `via` (schema 1.22): a struct's fields moved into one held
    /// value, every read respelled.
    RouteFieldAccess {
        /// The fields routed, by name.
        fields: Vec<String>,
        /// The held value they now live in.
        via: String,
        /// Only inside functions of these names; every function when empty.
        #[serde(default)]
        within: Vec<String>,
    },
    /// Every function of these names loses its `const` qualifier (schema
    /// 1.22): its body now reads through a smart pointer.
    DropConstFn {
        /// The functions, by name.
        functions: Vec<String>,
    },
    /// The method `method` takes `param` right after its `self`, and every
    /// method call of that name passes `arg` first, `test_arg` in test code
    /// (schema 1.20): a run's value threaded into a method.
    AddMethodArgument {
        /// The method, by name.
        method: String,
        /// The parameter, as written (`env: &HostEnv`).
        param: String,
        /// What a call passes.
        arg: String,
        /// What a call in test code passes.
        test_arg: String,
    },
    /// Each argument-less method call `recv.m()`, `m` one of `methods`,
    /// becomes `{to}m(&recv)` (schema 1.17): `path.exists()` asked of the seam
    /// a function holds as `files.exists(&path)`.
    MethodToCall {
        /// The method names (`exists`, `is_file`, `is_dir`).
        methods: Vec<String>,
        /// The prefix the call takes, ending in `.` or `::` (`files.`).
        to: String,
        /// Only inside functions of these names; every function when empty.
        #[serde(default)]
        within: Vec<String>,
        /// Whether a call inside a macro's arguments (`assert!(p.exists())`)
        /// is one too (schema 1.29); absent, it is left.
        #[serde(default)]
        macros: bool,
    },
    /// Each statement `f(ARGS);` calling one of `functions` binds its value:
    /// `let <bind> = f(ARGS);` (schema 1.13).
    BindCalls {
        /// The functions, by name as called.
        functions: Vec<String>,
        /// The binding each call's value takes.
        bind: String,
    },
    /// Each statement that only calls one of `functions` (`f(ARGS);`, or
    /// `let _ = f(ARGS);`) removed with its line (schema 1.16): a case's
    /// clean-up of a disk it no longer touches.
    DropCallStatements {
        /// The functions, by path as called (`std::fs::remove_dir_all`).
        functions: Vec<String>,
        /// Only inside functions of these names; every function when empty.
        #[serde(default)]
        within: Vec<String>,
    },
    /// Each statement `if !cfg!(<cfg>) { return; }` removed with its lines and
    /// the comment directly above it (schema 1.27): a case's skip off one
    /// platform, once what tied it there is gone.
    DropCfgReturns {
        /// The `cfg` as written inside `cfg!(…)` (`target_os = "linux"`).
        cfg: String,
    },
    /// Each function of these names gains `statement` as its body's first
    /// line, `$FN` respelled as its name (schema 1.14): a value each case
    /// binds for itself.
    BindAtEntry {
        /// The functions, by name.
        within: Vec<String>,
        /// The statement as written, `$FN` for the function's name.
        statement: String,
    },
    /// Every `const` item of these names removed, with its docs.
    RemoveConstItems {
        /// The item names.
        names: Vec<String>,
    },
    /// Every struct literal of `ty` holding `after` and not `field` gains
    /// `field: value` on the line after `after`'s.
    AddStructField {
        /// The type, as its literal's path ends.
        ty: String,
        /// The field the new one follows.
        after: String,
        /// The new field's name.
        field: String,
        /// Its value, as source.
        value: String,
    },
    /// Every struct literal of `ty` loses `field` where it sits alone on its
    /// line.
    RemoveStructField {
        /// The type, as its literal's path ends.
        ty: String,
        /// The field to remove.
        field: String,
    },
    /// Every or-pattern holding `after` gains `add` right after it.
    AddPatternAlternative {
        /// The alternative the new one follows, as spelled.
        after: String,
        /// The new alternative, as source.
        add: String,
    },
    /// Every call of a function any `from` path names keeps only its first
    /// `keep` arguments.
    KeepLeadingArguments {
        /// The paths, as written.
        from: Vec<String>,
        /// How many leading arguments stay.
        keep: usize,
    },
    /// Each of `functions` loses its first parameter and each bare call of it
    /// its first argument: `add-leading-argument` undone (schema 1.10). Only
    /// a parameter pattern or argument text listed in `only` goes, so a re-run
    /// cuts nothing.
    DropLeadingArgument {
        /// The functions, by name.
        functions: Vec<String>,
        /// The parameter patterns and argument texts that go (`fixture`,
        /// `&fixture`), whitespace ignored.
        only: Vec<String>,
        /// The position that goes (schema 1.19): absent, the first. A later
        /// one takes the comma before it, a value taken twice taken once.
        #[serde(default)]
        at: usize,
    },
    /// Each bare call of `functions` whose first argument is one of `from`
    /// (whitespace ignored) has it respelled `to`: a threaded value bound once
    /// under a shorter name (schema 1.11).
    RespellLeadingArgument {
        /// The functions, by name.
        functions: Vec<String>,
        /// The argument texts respelled (`(fixture, root)`).
        from: Vec<String>,
        /// Their replacement (`at`), never one of `from`.
        to: String,
        /// Only the calls inside functions of these names (schema 1.13):
        /// where the binding `to` names was made. Empty: the whole file.
        #[serde(default)]
        within: Vec<String>,
    },
    /// The argument at position `at` of each bare call of `functions` becomes
    /// a borrow, `&` written before it unless it already is one: a parameter
    /// that stopped consuming its value takes it by reference (schema 1.23).
    BorrowArgument {
        /// The functions, by name.
        functions: Vec<String>,
        /// The argument's position, counted from 0.
        at: usize,
        /// Only the calls inside functions of these names. Empty: the whole
        /// file.
        #[serde(default)]
        within: Vec<String>,
    },
    /// Every call `from(ARG, || BODY)` becomes `{ let <bind> = <ctor>(ARG);
    /// BODY }`: a scope a case installed becomes a value it holds (schema
    /// 1.10).
    InlineScopeCalls {
        /// The scope-installing paths, as written.
        from: Vec<String>,
        /// The binding the scope's value takes.
        bind: String,
        /// The constructor the scope's argument is handed to.
        ctor: String,
    },
    /// Every call `from(<binding>, || BODY)` becomes `BODY`, the binding's
    /// `let` gone with it where nothing else names it: a scope no reader asks
    /// any more (schema 1.25).
    DropScopeCalls {
        /// The scope-installing paths, as written.
        from: Vec<String>,
        /// The bindings whose scopes go, by name.
        bindings: Vec<String>,
    },
    /// A path respelled in `use` items and path expressions (not macro tokens:
    /// that is `rewrite-token-paths`).
    RewritePaths {
        /// The path as written.
        from: String,
        /// Its replacement.
        to: String,
    },
    /// `use <item>;` added to a file that calls `.<method>(..)` without it.
    ImportForCalls {
        /// The item to import.
        item: String,
        /// The method whose calls need it in scope.
        method: String,
    },
    /// A call of `.<method>(..)` whose receiver chain calls any of `flags`
    /// becomes `.<to>`, each `$<flag>` in `to` spelled `true` or `false` by
    /// whether the chain calls it (schema 1.2). A chain calling none is kept.
    ChainFlags {
        /// The method whose calls are rewritten.
        method: String,
        /// The chain methods that matter.
        flags: Vec<String>,
        /// The replacement call, `$<flag>` for each flag's truth.
        to: String,
    },
    /// A whole call chain rooted at a zero-argument `<root>()` and ending at
    /// `.<terminal>(..)`, calling each of `methods` once and nothing else,
    /// becomes `to`, each `$<method>` spelled as that method's argument.
    CollapseChain {
        /// The call the chain starts from, by its last path segment.
        root: String,
        /// The methods between root and terminal, each exactly once.
        methods: Vec<String>,
        /// The method that ends the chain.
        terminal: String,
        /// The replacement, `$<method>` for each method's argument.
        to: String,
        /// Only inside these functions, when any are named.
        #[serde(default)]
        within: Vec<String>,
    },
    /// Every call of a macro named in `from` respelled by `to`, whose `$args`
    /// is the call's arguments and `$,args` is `, ` and them or nothing
    /// (schema 1.3).
    RespellMacro {
        /// The macro names, without `!`.
        from: Vec<String>,
        /// The replacement, as written.
        to: String,
    },
    /// `lint` removed from every `allow`/`expect` list, an attribute left with
    /// nothing else removed whole (schema 1.3).
    DropLintWaivers {
        /// The lint, as an attribute spells it.
        lint: String,
    },
    /// Each of `functions`, bottom-up, takes `param` first, and each of its
    /// calls passes `arg` first: one value threaded down a call chain, as a
    /// verb's `&mut Input` is (schema 1.3).
    AddLeadingArgument {
        /// The functions, by name, callee before caller.
        functions: Vec<String>,
        /// The parameter as written, `name: Type`.
        param: String,
        /// The argument each call passes, as written.
        arg: String,
        /// The argument a call in test code passes, as written: a fixture,
        /// since a test has no caller's value in scope.
        test_arg: String,
    },
    /// The zero-argument `root()` of every chain ending at one of
    /// `terminals`, calling only `methods` between, respelled `to`; the chain
    /// itself kept.
    RedirectChainRoot {
        /// The call the chain starts from, by its last path segment.
        root: String,
        /// The methods a chain may call, each any number of times.
        methods: Vec<String>,
        /// The methods that may end the chain.
        terminals: Vec<String>,
        /// What the root call becomes, as written.
        to: String,
    },
    /// A spawn that only carries bytes to stdin — bound, written, then handed
    /// to `<finish>(child)` and named nowhere else — folded into
    /// `<command>.<to>(&input)` (schema 1.4).
    FoldStdinPipe {
        /// The door constructor the command must be rooted in, by its last
        /// path segment: a plain `Command` handed in is left alone.
        root: String,
        /// The door's type, by its last path segment: a function of the same
        /// file returning it starts a door too (schema 1.26).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        door: Option<String>,
        /// The function the child is finished by, by its last path segment.
        finish: String,
        /// The method the command's run becomes.
        to: String,
    },
    /// A held child only waited on — bound by `<held>(args)`, waited into a
    /// `let`, and named nowhere else — folded into `<both>(|| <to>(args),
    /// || { the statements between })`, their bindings returned (schema 1.4).
    FoldHeldWait {
        /// The function that spawns the held child, by its last path segment.
        held: String,
        /// The function that runs the same child to its end in process.
        to: String,
        /// The two-sided join both halves run in, as written.
        both: String,
    },
    /// `// <mark>` above every statement calling `call`, unless already marked
    /// `PROCESS-BOUNDARY` (schema 1.4).
    MarkCalls {
        /// The function whose calls are marked, by its last path segment.
        call: String,
        /// The comment written above the statement.
        mark: String,
    },
    /// A `let`-else whole read of `read` consumed only by `.lines()` moves onto
    /// the streamed line iterator `to` (schema 1.7).
    StreamLines {
        /// The eager read, as spelled.
        read: String,
        /// The streamed line iterator, as spelled.
        to: String,
    },
    /// A whole read of `read` whose one use is `consumer(&text)` folds into
    /// the streamed read `to` that answers the same, its binding renamed
    /// `bind` (schema 1.8).
    FoldRead {
        /// The eager read, as spelled.
        read: String,
        /// The function the text is passed to, as spelled.
        consumer: String,
        /// The streamed read answering what `consumer` did, as spelled.
        to: String,
        /// The binding's new name.
        bind: String,
        /// Whether `consumer` over empty text equals its answer's default, so
        /// a `.unwrap_or_default()` read folds too.
        #[serde(default)]
        empty_is_default: bool,
    },
    /// The two parameters `pair` of each of `functions` fold into one tuple
    /// parameter, and every bare call's matching arguments with them
    /// (schema 1.6).
    PairArguments {
        /// The functions, by name.
        functions: Vec<String>,
        /// The two parameter names, in the tuple's order.
        pair: [String; 2],
        /// The pair's positions at a call, for a file holding no definition
        /// (a test calling `land::verify`): its calls are folded there
        /// (schema 1.9). Absent, such a file is left.
        #[serde(default)]
        at: Option<[usize; 2]>,
    },
    /// In every function taking the parameter `param` (as written, `root:
    /// &Path`), each call spelled as one of `here` (`Path::new(".")`) becomes
    /// its name (schema 1.5).
    HereToParam {
        /// The parameter the lookup starts from instead, by its pattern.
        param: String,
        /// The spellings of the process working directory replaced.
        here: Vec<String>,
    },
    /// `let <name> = <root>();` whose `<name>` the block later spawns becomes
    /// `<to>()`, with `// <mark>` above it (schema 1.4).
    RedirectSpawnedRoot {
        /// The call the binding is made from, by its last path segment.
        root: String,
        /// What it becomes.
        to: String,
        /// The comment written above the binding.
        mark: String,
    },
    /// Match chunks named `<chunk_prefix>*` split into one `<case_prefix>_<id>`
    /// function per case and a `<table>` of them.
    SplitDispatch {
        /// The chunk functions' name prefix.
        chunk_prefix: String,
        /// The case functions' name prefix.
        case_prefix: String,
        /// The table's name.
        table: String,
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
    // THE ONE DOCUMENT ACQUISITION (CLOUD-849): `rules::parse_node`, never a
    // second `Format::read` with its own error mapping.
    let node = crate::rules::parse_node(format, text).map_err(|_| NotARecipe::Unparsed)?;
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

/// The `respell-leading-argument` step over `text`: each of `functions` in
/// turn, inside `within`'s functions where it names any.
/// [`Step::BorrowArgument`]: one parse for every name.
fn borrow_each(
    text: &str,
    edition: crate::codemod::Edition,
    functions: &[String],
    (at, within): (usize, &[String]),
) -> Result<String, crate::codemod::CouldNotLook> {
    crate::codemod::borrow_arguments(text, edition, &strs(functions), (at, &strs(within)))
}

fn respell_leading(
    text: &str,
    edition: crate::codemod::Edition,
    functions: &[String],
    (from, to, within): (&[String], &str, &[String]),
) -> Result<String, crate::codemod::CouldNotLook> {
    let from: Vec<&str> = from.iter().map(String::as_str).collect();
    let within: Vec<&str> = within.iter().map(String::as_str).collect();
    // ONE PARSE FOR EVERY NAME (CLOUD-2904): folding name by name re-parsed
    // the file per name, and a 300-name step never finished on `lib.rs`.
    crate::codemod::respell_leading_arguments(text, edition, &strs(functions), (&from, to, &within))
}

/// The test-door steps — a chain's root respelled, a stdin pipe folded, a
/// spawned binding's root respelled — applied to `text`.
/// A recipe's list of names as the borrowed slices a primitive takes.
fn strs(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

/// A `collapse-chain` step applied to `text`; any other step leaves it as is.
fn collapse_step(
    step: &Step,
    text: &str,
    edition: crate::codemod::Edition,
) -> Result<String, crate::codemod::CouldNotLook> {
    let Step::CollapseChain {
        root,
        methods,
        terminal,
        to,
        within,
    } = step
    else {
        return Ok(text.to_owned());
    };
    crate::codemod::collapse_chain_within(
        text,
        edition,
        (root, &strs(methods), terminal),
        (to, &strs(within)),
    )
}

/// `pair-arguments` applied to each named function in turn.
fn pair_each(
    text: &str,
    edition: crate::codemod::Edition,
    functions: &[String],
    (pair, at): (&[String; 2], Option<[usize; 2]>),
) -> Result<String, crate::codemod::CouldNotLook> {
    functions
        .iter()
        .try_fold(text.to_owned(), |text, function| {
            crate::codemod::pair_arguments(
                &text,
                edition,
                function,
                (pair[0].as_str(), pair[1].as_str()),
                at.map(|[first, second]| (first, second)),
            )
        })
}

/// `join-tuple-argument` applied to each named function in turn.
fn join_each(
    text: &str,
    edition: crate::codemod::Edition,
    functions: &[String],
    (first, at): (&str, Option<usize>),
) -> Result<String, crate::codemod::CouldNotLook> {
    functions
        .iter()
        .try_fold(text.to_owned(), |text, function| {
            crate::codemod::join_tuple_argument(&text, edition, function, first, at)
        })
}

/// `drop-leading-argument` applied to each named function in turn, at `at`.
fn drop_each(
    text: &str,
    edition: crate::codemod::Edition,
    functions: &[String],
    (only, at): (&[String], usize),
) -> Result<String, crate::codemod::CouldNotLook> {
    let only: Vec<&str> = only.iter().map(String::as_str).collect();
    functions
        .iter()
        .try_fold(text.to_owned(), |text, function| {
            crate::codemod::drop_argument_at(&text, edition, function, &only, at)
        })
}

fn door_step(
    step: &Step,
    text: &str,
    edition: crate::codemod::Edition,
) -> Result<String, crate::codemod::CouldNotLook> {
    match step {
        Step::KeepLeadingArguments { from, keep } => {
            crate::codemod::keep_leading_arguments(text, edition, &strs(from), *keep)
        }
        Step::InlineScopeCalls { from, bind, ctor } => {
            crate::codemod::inline_scope_calls(text, edition, &strs(from), (bind, ctor))
        }
        Step::DropScopeCalls { from, bindings } => {
            crate::codemod::drop_scope_calls(text, edition, &strs(from), &strs(bindings))
        }
        Step::JoinTupleArgument {
            functions,
            first,
            at,
        } => join_each(text, edition, functions, (first, *at)),
        Step::DropLeadingArgument {
            functions,
            only,
            at,
        } => drop_each(text, edition, functions, (only, *at)),
        Step::RespellLeadingArgument {
            functions,
            from,
            to,
            within,
        } => respell_leading(text, edition, functions, (from, to, within)),
        Step::BorrowArgument {
            functions,
            at,
            within,
        } => borrow_each(text, edition, functions, (*at, within)),
        Step::RemoveConstItems { names } => {
            crate::codemod::remove_const_items(text, edition, &strs(names))
        }
        Step::BindCalls { functions, bind } => {
            crate::codemod::bind_calls(text, edition, &strs(functions), bind)
        }
        Step::DropCallStatements { functions, within } => {
            crate::codemod::drop_call_statements(text, edition, &strs(functions), &strs(within))
        }
        Step::DropCfgReturns { cfg } => crate::codemod::drop_cfg_returns(text, edition, cfg),
        Step::DropLintWaivers { lint } => crate::codemod::drop_lint_waivers(text, edition, lint),
        item @ (Step::MethodToCall { .. }
        | Step::BindAtEntry { .. }
        | Step::AddMethodArgument { .. }
        | Step::AddStructField { .. }
        | Step::RemoveStructField { .. }
        | Step::AddPatternAlternative { .. }
        | Step::ReplaceLetInitializer { .. }
        | Step::RespellExpression { .. }
        | Step::RouteFieldAccess { .. }
        | Step::DropConstFn { .. }) => item_step(item, text, edition),
        Step::RedirectChainRoot {
            root,
            methods,
            terminals,
            to,
        } => {
            let (methods, terminals) = (strs(methods), strs(terminals));
            crate::codemod::redirect_chain_root(text, edition, (root, &methods, &terminals), to)
        }
        Step::FoldStdinPipe { .. } | Step::FoldHeldWait { .. } => child_step(step, text, edition),
        Step::RedirectSpawnedRoot { root, to, mark } => {
            crate::codemod::redirect_spawned_root(text, edition, (root, to), mark)
        }
        Step::MarkCalls { call, mark } => crate::codemod::mark_calls(text, edition, call, mark),
        Step::StreamLines { read, to } => crate::codemod::stream_lines(text, edition, (read, to)),
        Step::FoldRead {
            read,
            consumer,
            to,
            bind,
            empty_is_default,
        } => crate::codemod::fold_read(
            text,
            edition,
            crate::codemod::Fold {
                read,
                consumer,
                to,
                bind,
                empty_is_default: *empty_is_default,
            },
        ),
        Step::PairArguments {
            functions,
            pair,
            at,
        } => pair_each(text, edition, functions, (pair, *at)),
        Step::HereToParam { param, here } => {
            let here = strs(here);
            crate::codemod::here_to_param(text, edition, param, &here)
        }
        _ => Ok(text.to_owned()),
    }
}

/// The steps that fold a live child into a run — split from [`door_step`].
fn child_step(
    step: &Step,
    text: &str,
    edition: crate::codemod::Edition,
) -> Result<String, crate::codemod::CouldNotLook> {
    match step {
        Step::FoldStdinPipe {
            root,
            door,
            finish,
            to,
        } => crate::codemod::fold_stdin_pipe(text, edition, (root, door.as_deref()), finish, to),
        Step::FoldHeldWait { held, to, both } => {
            crate::codemod::fold_held_wait(text, edition, (held, to), both)
        }
        _ => Ok(text.to_owned()),
    }
}

/// The steps that change one item's shape — a struct's fields, a method's
/// parameters and calls, a pattern's alternatives — split from [`door_step`].
fn item_step(
    step: &Step,
    text: &str,
    edition: crate::codemod::Edition,
) -> Result<String, crate::codemod::CouldNotLook> {
    match step {
        Step::BindAtEntry { within, statement } => {
            crate::codemod::bind_at_entry(text, edition, &strs(within), statement)
        }
        Step::MethodToCall {
            methods,
            to,
            within,
            macros,
        } => {
            let (methods, within) = (strs(methods), strs(within));
            let moved = crate::codemod::method_to_call(text, edition, (&methods, to), &within)?;
            if !macros {
                return Ok(moved);
            }
            crate::codemod::method_to_call_in_macros(&moved, edition, (&methods, to), &within)
        }
        Step::AddMethodArgument {
            method,
            param,
            arg,
            test_arg,
        } => crate::codemod::add_method_argument(text, edition, method, (param, arg, test_arg)),
        Step::AddStructField {
            ty,
            after,
            field,
            value,
        } => crate::codemod::add_struct_field(text, edition, (ty, after), (field, value)),
        Step::RemoveStructField { ty, field } => {
            crate::codemod::remove_struct_field(text, edition, ty, field)
        }
        Step::AddPatternAlternative { after, add } => {
            crate::codemod::add_pattern_alternative(text, edition, after, add)
        }
        Step::ReplaceLetInitializer {
            name,
            from,
            to,
            within,
        } => {
            crate::codemod::replace_let_initializer(text, edition, (name, from, to), &strs(within))
        }
        Step::RespellExpression { from, to, within } => {
            crate::codemod::respell_expression(text, edition, (from, to), &strs(within))
        }
        Step::RouteFieldAccess {
            fields,
            via,
            within,
        } => crate::codemod::route_field_access(text, edition, (&strs(fields), via), &strs(within)),
        Step::DropConstFn { functions } => {
            crate::codemod::drop_const_fn(text, edition, &strs(functions))
        }
        _ => Ok(text.to_owned()),
    }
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
            Step::RewriteTokenPaths { from, to, within } => {
                let within: Vec<&str> = within.iter().map(String::as_str).collect();
                crate::codemod::rewrite_token_paths_within(&text, edition, (from, to), &within)?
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
            Step::RenameMethodCalls { from, to } => {
                crate::codemod::rename_method_calls(&text, edition, from, to)?
            }
            Step::RedirectCalls { from, to, within } => {
                let from: Vec<&str> = from.iter().map(String::as_str).collect();
                let within: Vec<&str> = within.iter().map(String::as_str).collect();
                crate::codemod::redirect_calls_within(&text, edition, (&from, to), &within)?
            }
            Step::RewritePaths { from, to } => {
                crate::codemod::rewrite_paths(&text, edition, from, to)?
            }
            Step::ImportForCalls { item, method } => {
                crate::codemod::import_for_calls(&text, edition, item, method)?
            }
            Step::SplitDispatch {
                chunk_prefix,
                case_prefix,
                table,
            } => crate::codemod::split_dispatch(&text, edition, chunk_prefix, case_prefix, table)?,
            Step::ChainFlags { method, flags, to } => {
                chain_flags(&text, edition, method, (flags, to))?
            }
            Step::CollapseChain { .. } => collapse_step(step, &text, edition)?,
            Step::AddLeadingArgument {
                functions,
                param,
                arg,
                test_arg,
            } => {
                let also = respelled_into(&recipe.steps, functions);
                threaded(&text, edition, functions, (param, arg, test_arg), &also)?
            }
            Step::RespellMacro { from, to } => {
                crate::codemod::respell_macro(&text, edition, &strs(from), to)?
            }
            door @ (Step::DropLintWaivers { .. }
            | Step::RedirectChainRoot { .. }
            | Step::FoldStdinPipe { .. }
            | Step::FoldHeldWait { .. }
            | Step::RedirectSpawnedRoot { .. }
            | Step::MarkCalls { .. }
            | Step::HereToParam { .. }
            | Step::StreamLines { .. }
            | Step::FoldRead { .. }
            | Step::PairArguments { .. }
            | Step::JoinTupleArgument { .. }
            | Step::KeepLeadingArguments { .. }
            | Step::InlineScopeCalls { .. }
            | Step::DropScopeCalls { .. }
            | Step::DropLeadingArgument { .. }
            | Step::RespellLeadingArgument { .. }
            | Step::BorrowArgument { .. }
            | Step::RemoveConstItems { .. }
            | Step::BindCalls { .. }
            | Step::DropCallStatements { .. }
            | Step::DropCfgReturns { .. }
            | Step::BindAtEntry { .. }
            | Step::AddStructField { .. }
            | Step::AddMethodArgument { .. }
            | Step::RemoveStructField { .. }
            | Step::AddPatternAlternative { .. }
            | Step::ReplaceLetInitializer { .. }
            | Step::RespellExpression { .. }
            | Step::RouteFieldAccess { .. }
            | Step::DropConstFn { .. }
            | Step::MethodToCall { .. }) => door_step(door, &text, edition)?,
        };
    }
    Ok(text)
}

/// The `chain-flags` step: each call ending `method` is respelled as `to`,
/// with every `$flag` placeholder answered by whether the chain called it.
fn chain_flags(
    text: &str,
    edition: crate::codemod::Edition,
    method: &str,
    (flags, to): (&[String], &str),
) -> Result<String, crate::codemod::CouldNotLook> {
    let rewrite = |chain: &[String]| {
        let set: Vec<(&String, bool)> = flags
            .iter()
            .map(|flag| (flag, chain.iter().any(|called| called == flag)))
            .collect();
        set.iter().any(|(_, on)| *on).then(|| {
            set.iter().fold(to.to_owned(), |spelled, (flag, on)| {
                spelled.replace(&format!("${flag}"), if *on { "true" } else { "false" })
            })
        })
    };
    crate::codemod::rewrite_calls_by_chain(text, edition, method, &rewrite)
}

/// `source` with one leading argument threaded through each of `functions`,
/// callee before caller.
fn threaded(
    source: &str,
    edition: crate::codemod::Edition,
    functions: &[String],
    (param, arg, test_arg): (&str, &str, &str),
    also: &[&str],
) -> Result<String, crate::codemod::CouldNotLook> {
    let among: Vec<&str> = functions.iter().map(String::as_str).collect();
    // ONE PARSE FOR EVERY NAME (CLOUD-2904): a 400-name step parsed each file
    // once per name, 37 minutes a pass over this repository.
    crate::codemod::add_leading_arguments_among(
        source,
        edition,
        &among,
        (param, arg, test_arg),
        also,
        &among,
    )
}

/// The spellings a `respell-leading-argument` step of the recipe turns a
/// leading argument of one of `functions` into, matched by last path segment
/// (`crate::record::f` is `record::f`): an add step counts a call already
/// passing one of them as threaded, so the recipe re-runs to nothing.
fn respelled_into<'a>(steps: &'a [Step], functions: &[String]) -> Vec<&'a str> {
    let last = |name: &str| name.rsplit("::").next().unwrap_or(name).to_owned();
    let wanted: Vec<String> = functions.iter().map(|one| last(one)).collect();
    steps
        .iter()
        .filter_map(|step| match step {
            Step::RespellLeadingArgument { functions, to, .. }
                if functions.iter().any(|one| wanted.contains(&last(one))) =>
            {
                Some(to.as_str())
            }
            _ => None,
        })
        .collect()
}

/// Whether `path` is one the recipe skips.
#[must_use]
pub fn skips(recipe: &Recipe, path: &str) -> bool {
    if !recipe.roots.is_empty()
        && !recipe
            .roots
            .iter()
            .any(|root| path.starts_with(root.as_str()))
    {
        return true;
    }
    recipe.skip.iter().any(|suffix| {
        if suffix.ends_with('/') {
            path.contains(suffix.as_str())
        } else {
            path.ends_with(suffix.as_str())
        }
    })
}

/// The identifiers a file must contain for `recipe` to rewrite anything in it:
/// one per step, each a token no whitespace can split (a path's last segment,
/// an identifier, a program name, a lint's last segment, `Command`). A file
/// holding none of them is no candidate, so it is never read whole or parsed.
#[must_use]
pub fn literals(recipe: &Recipe) -> Vec<String> {
    let last = |path: &str| path.rsplit("::").next().unwrap_or(path).trim().to_owned();
    let mut found: Vec<String> = recipe
        .steps
        .iter()
        .flat_map(|step| match step {
            Step::RewriteTokenPaths { from, .. } | Step::RewritePaths { from, .. } => {
                vec![last(from)]
            }
            Step::RewriteIdentTokens { from, .. } | Step::RenameMethodCalls { from, .. } => {
                vec![from.clone()]
            }
            Step::MethodToCall { methods, .. } => methods.clone(),
            Step::AddMethodArgument { method, .. } => vec![method.clone()],
            Step::ReplaceLetInitializer { name, .. } => vec![name.clone()],
            Step::RespellExpression { from, .. } => vec![
                // The first identifier: every match spells it.
                from.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .find(|word| !word.is_empty())
                    .unwrap_or(from)
                    .to_owned(),
            ],
            Step::RouteFieldAccess { fields, .. } => fields.clone(),
            Step::RedirectSpawns { program, .. } => vec![program.clone()],
            Step::RespellConstructors { .. } => vec![String::from("Command")],
            Step::DropCfgReturns { .. } => vec![String::from("cfg")],
            Step::DropExpects { lint }
            | Step::DropExpectsWithout { lint, .. }
            | Step::DropLintWaivers { lint } => vec![last(lint)],
            Step::RedirectCalls { from, .. }
            | Step::KeepLeadingArguments { from, .. }
            | Step::InlineScopeCalls { from, .. }
            | Step::DropScopeCalls { from, .. }
            | Step::DropCallStatements {
                functions: from, ..
            } => from.iter().map(|path| last(path)).collect(),
            Step::DropLeadingArgument { functions, .. }
            | Step::JoinTupleArgument { functions, .. }
            | Step::RespellLeadingArgument { functions, .. }
            | Step::BorrowArgument { functions, .. }
            | Step::BindCalls { functions, .. }
            | Step::DropConstFn { functions }
            | Step::BindAtEntry {
                within: functions, ..
            } => functions.clone(),
            Step::RemoveConstItems { names } => names.clone(),
            Step::AddStructField { ty, .. } | Step::RemoveStructField { ty, .. } => {
                vec![format!("{ty} {{")]
            }
            Step::ImportForCalls { method, .. } | Step::ChainFlags { method, .. } => {
                vec![method.clone()]
            }
            Step::SplitDispatch { chunk_prefix, .. } => vec![chunk_prefix.clone()],
            Step::AddPatternAlternative { after, .. } => vec![last(after)],
            Step::CollapseChain { terminal, .. } => vec![terminal.clone()],
            Step::StreamLines { read, .. } | Step::FoldRead { read, .. } => {
                vec![read.rsplit("::").next().unwrap_or(read).to_owned()]
            }
            Step::AddLeadingArgument { functions, .. } | Step::PairArguments { functions, .. } => {
                functions.clone()
            }
            Step::RespellMacro { from, .. } => from.clone(),
            Step::RedirectChainRoot { root, .. } | Step::RedirectSpawnedRoot { root, .. } => {
                vec![format!("{root}()")]
            }
            Step::FoldStdinPipe { finish, .. } => vec![format!("{finish}(")],
            Step::FoldHeldWait { held, .. } => vec![format!("{held}(")],
            Step::MarkCalls { call, .. } => vec![format!("{call}(")],
            Step::HereToParam { param, .. } => {
                vec![param.split(':').next().unwrap_or(param).trim().to_owned()]
            }
        })
        .filter(|literal| !literal.is_empty())
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Whether the file at `path` holds any of `literals`, read as a stream that
/// stops at the first line holding one: the lazy half of [`run`].
fn is_candidate(files: &dyn crate::fsio::files::Files, path: &Path, literals: &[String]) -> bool {
    let Ok(source) = files.open(path) else {
        return false;
    };
    crate::fsio::stream::fold_lines_of(source, false, |_, line| {
        if literals
            .iter()
            .any(|literal| line.contains(literal.as_str()))
        {
            std::ops::ControlFlow::Break(true)
        } else {
            std::ops::ControlFlow::Continue(false)
        }
    })
    .unwrap_or(false)
}

/// `recipe` with every `{base}` in its steps spelled `base`.
fn based(recipe: &Recipe, base: &str) -> Recipe {
    Recipe {
        steps: recipe
            .steps
            .iter()
            .map(|step| based_step(step, base))
            .collect(),
        ..recipe.clone()
    }
}

fn based_step(step: &Step, base: &str) -> Step {
    let mut step = step.clone();
    let spell = |text: &mut String| *text = text.replace("{base}", base);
    match &mut step {
        Step::RewriteTokenPaths { from, to, .. }
        | Step::RewriteIdentTokens { from, to }
        | Step::RewritePaths { from, to } => {
            spell(from);
            spell(to);
        }
        Step::RedirectSpawns { to, .. }
        | Step::ChainFlags { to, .. }
        | Step::CollapseChain { to, .. }
        | Step::RedirectChainRoot { to, .. }
        | Step::RespellMacro { to, .. } => spell(to),
        Step::RespellConstructors { rules } => {
            for rule in rules {
                spell(&mut rule.to);
            }
        }
        Step::RedirectCalls { from, to, within } => {
            from.iter_mut().chain(within).for_each(spell);
            spell(to);
        }
        // THE FUNCTIONS A STEP NAMES ARE SPELLED TOO (schema 1.28): a name two
        // files define is bare in its own (`base = ""`) and qualified in every
        // other, so a step reaches one definition and never its namesake.
        Step::AddLeadingArgument { functions, .. } => functions.iter_mut().for_each(spell),
        Step::RespellLeadingArgument {
            functions, within, ..
        } => functions.iter_mut().chain(within).for_each(spell),
        Step::MethodToCall { within, .. } => within.iter_mut().for_each(spell),
        Step::KeepLeadingArguments { from, .. } => from.iter_mut().for_each(spell),
        Step::ImportForCalls { item, .. } => spell(item),
        Step::DropExpects { .. }
        | Step::DropExpectsWithout { .. }
        | Step::SplitDispatch { .. }
        | Step::DropLintWaivers { .. }
        | Step::FoldStdinPipe { .. }
        | Step::FoldHeldWait { .. }
        | Step::RedirectSpawnedRoot { .. }
        | Step::MarkCalls { .. }
        | Step::HereToParam { .. }
        | Step::StreamLines { .. }
        | Step::FoldRead { .. }
        | Step::InlineScopeCalls { .. }
        | Step::DropScopeCalls { .. }
        | Step::DropLeadingArgument { .. }
        | Step::BorrowArgument { .. }
        | Step::RenameMethodCalls { .. }
        | Step::AddMethodArgument { .. }
        | Step::ReplaceLetInitializer { .. }
        | Step::RespellExpression { .. }
        | Step::RouteFieldAccess { .. }
        | Step::DropConstFn { .. }
        | Step::RemoveConstItems { .. }
        | Step::BindCalls { .. }
        | Step::DropCallStatements { .. }
        | Step::DropCfgReturns { .. }
        | Step::BindAtEntry { .. }
        | Step::AddStructField { .. }
        | Step::RemoveStructField { .. }
        | Step::AddPatternAlternative { .. }
        | Step::PairArguments { .. }
        | Step::JoinTupleArgument { .. } => {}
    }
    step
}

/// The recipe for the file at `relative`: `{base}` spelled by the first
/// `bases` rule covering it, `None` when none does and a step needs one.
fn for_file(recipe: &Recipe, relative: &str) -> Option<Recipe> {
    if recipe.bases.is_empty() {
        return Some(recipe.clone());
    }
    recipe
        .bases
        .iter()
        .find(|rule| relative.starts_with(rule.under.as_str()))
        .map(|rule| based(recipe, &rule.base))
}

/// What one pass of a recipe over a tree found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ran {
    /// `.rs` files streamed for the recipe's literals.
    pub scanned: usize,
    /// Candidates: read whole and parsed.
    pub parsed: usize,
    /// Files the recipe changes (written back unless a dry run).
    pub rewritten: usize,
    /// Files that could not be read, parsed or written.
    pub refused: usize,
}

/// Why a recipe was not run at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotRun {
    /// The recipe file could not be read or is no recipe this engine reads.
    NotARecipe,
    /// The fixture at this index does not rewrite to its `after`, so the
    /// recipe would edit the tree wrongly.
    FixtureRefused(usize),
    /// The fixture at this index rewrites again when its `after` is run: the
    /// recipe is not idempotent, so a re-run (the proof every migration owes)
    /// would edit what the first run already rewrote (AU19: a rewrite whose
    /// `to` contains its `from` doubled six calls).
    FixtureRewritesAgain(usize),
    /// The tree under the root could not be listed.
    Unlisted,
}

/// `recipe` over every `.rs` file of the tree at `root` (the one tree walk,
/// `.gitignore` honoured) that it does not skip, once each of its fixtures
/// rewrites to its `after`. Lazy: each file is streamed for [`literals`], and
/// only a candidate is read whole, since the lossless parse takes one `&str`
/// (owner-admitted 16 Dec). A file under a `fixtures/` directory is input a
/// case reads byte for byte, never code to migrate. `write` false is the dry
/// run `codemod list` and `doctor` ask for.
///
/// # Errors
///
/// [`NotRun`] when a fixture refuses or the tree cannot be listed; nothing is
/// written then.
pub fn run(
    env: &batten_ambient::host::HostEnv,
    files_seam: &dyn crate::fsio::files::Files,
    recipe: &Recipe,
    root: &Path,
    write: bool,
) -> Result<Ran, NotRun> {
    let first = recipe
        .bases
        .first()
        .map_or_else(|| recipe.clone(), |rule| based(recipe, &rule.base));
    for (at, fixture) in recipe.fixtures.iter().enumerate() {
        if apply(&first, &fixture.before).ok().as_deref() != Some(fixture.after.as_str()) {
            return Err(NotRun::FixtureRefused(at));
        }
        if apply(&first, &fixture.after).ok().as_deref() != Some(fixture.after.as_str()) {
            return Err(NotRun::FixtureRewritesAgain(at));
        }
    }
    let literals = literals(recipe);
    let files = crate::git::tree_files(env, root).map_err(|_| NotRun::Unlisted)?;
    let mut ran = Ran::default();
    for relative in files.iter().filter(|file| {
        Path::new(file.as_str())
            .extension()
            .is_some_and(|ext| ext == "rs")
            && !file.split('/').any(|segment| segment == "fixtures")
            && !skips(recipe, file)
    }) {
        let file = root.join(relative);
        ran.scanned += 1;
        let Some(recipe) = for_file(recipe, relative) else {
            continue;
        };
        if !is_candidate(files_seam, &file, &literals) {
            continue;
        }
        let Some(source) = read_whole(files_seam, &file) else {
            ran.refused += 1;
            continue;
        };
        ran.parsed += 1;
        match apply(&recipe, &source) {
            Ok(edited) if edited != source => {
                if !write || files_seam.replace(&file, edited.as_bytes()).is_ok() {
                    ran.rewritten += 1;
                } else {
                    ran.refused += 1;
                }
            }
            Ok(_) => {}
            Err(_) => ran.refused += 1,
        }
    }
    if !recipe.tree.is_empty() {
        let mut sources = std::collections::BTreeMap::new();
        let mut manifests = std::collections::BTreeMap::new();
        for relative in &files {
            let into = if Path::new(relative)
                .extension()
                .is_some_and(|ext| ext == "rs")
                && !relative.split('/').any(|segment| segment == "fixtures")
                && !skips(recipe, relative)
            {
                &mut sources
            } else if relative.ends_with("Cargo.toml") {
                &mut manifests
            } else {
                continue;
            };
            match read_whole(files_seam, &root.join(relative)) {
                Some(text) => {
                    into.insert(relative.clone(), text);
                }
                None => ran.refused += 1,
            }
        }
        ran.parsed += sources.len();
        for (relative, text) in apply_tree(&recipe.tree, &sources, &manifests) {
            if !write
                || files_seam
                    .replace(&root.join(&relative), text.as_bytes())
                    .is_ok()
            {
                ran.rewritten += 1;
            } else {
                ran.refused += 1;
            }
        }
    }
    Ok(ran)
}

/// A file read whole: the one whole-file read of a codemod run (owner-admitted
/// 16 Dec), reached only for a candidate or a tree recipe's inputs.
fn read_whole(files: &dyn crate::fsio::files::Files, path: &Path) -> Option<String> {
    files.source_text(path).ok()
}

/// [`run`] over an [`Available`] recipe: parsed from its text first.
///
/// # Errors
///
/// [`NotRun::NotARecipe`] when its text is missing or no recipe, else as [`run`].
pub fn run_available(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    available: &Available,
    root: &Path,
    write: bool,
) -> Result<Ran, NotRun> {
    let text = available.text.as_deref().ok_or(NotRun::NotARecipe)?;
    let recipe = parse(&available.file, text).map_err(|_| NotRun::NotARecipe)?;
    run(env, files, &recipe, root, write)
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

    /// Fails by: a flag's truth spelled wrong, or a chain that sets no flag
    /// rewritten anyway.
    #[test]
    fn chain_flags_spell_each_flag_the_chain_sets() {
        let recipe = parse(
            "r.toml",
            r#"
requires = "^1.2"
summary = "keep the streams the chain set"
edition = "2024"
steps = [{ primitive = "chain-flags", method = "streamed_output", flags = ["stdin", "stdout"], to = "streamed_output_keeping(K { stdin: $stdin, stdout: $stdout })" }]
"#,
        )
        .expect("the recipe");
        assert_eq!(
            apply(&recipe, "fn f() { c.stdout(p).streamed_output(); }\n").expect("applies"),
            "fn f() { c.stdout(p).streamed_output_keeping(K { stdin: false, stdout: true }); }\n"
        );
        let untouched = "fn f() { c.arg(x).streamed_output(); }\n";
        assert_eq!(apply(&recipe, untouched).expect("applies"), untouched);
    }

    /// Fails by: `{base}` left unspelled, or spelled by a rule that does not
    /// cover the file (the engine's own `crate` written into a test).
    #[test]
    fn a_base_is_spelled_per_file_by_the_first_rule_covering_it() {
        let root = crate::scratch::scratch("codemod-run-bases");
        crate::gitwrite::init_on_main(&root).expect("make the repository");
        std::fs::create_dir_all(root.join("k/src")).expect("make src");
        std::fs::create_dir_all(root.join("k/tests")).expect("make tests");
        let call = "fn f() { let t = std::fs::read_to_string(p); }\n";
        std::fs::write(root.join("k/src/a.rs"), call).expect("write");
        std::fs::write(root.join("k/tests/b.rs"), call).expect("write");
        let recipe = parse(
            "r.toml",
            r#"
requires = "^1.2"
summary = "reads move to fsio"
edition = "2024"
bases = [{ under = "k/src/", base = "crate" }, { under = "k/", base = "batten" }]
steps = [{ primitive = "redirect-calls", from = ["std::fs::read_to_string"], to = "{base}::fsio::read_to_string" }]
"#,
        )
        .expect("the recipe");
        assert_eq!(
            run(
                &batten_ambient::host::HostEnv::default(),
                &crate::fsio::disk::Disk,
                &recipe,
                &root,
                true
            )
            .expect("a run")
            .rewritten,
            2
        );
        let read = |path: &str| crate::fsio::stream::source_text(root.join(path)).expect("read");
        assert_eq!(
            read("k/src/a.rs"),
            "fn f() { let t = crate::fsio::read_to_string(p); }\n"
        );
        assert_eq!(
            read("k/tests/b.rs"),
            "fn f() { let t = batten::fsio::read_to_string(p); }\n"
        );
    }

    /// Fails by: a function two files define threaded in both, or its
    /// qualified call in another file left without the argument.
    #[test]
    fn a_step_names_one_files_function_and_never_its_namesake() {
        let root = crate::scratch::scratch("codemod-run-namesake");
        crate::gitwrite::init_on_main(&root).expect("make the repository");
        let write = |path: &str, text: &str| std::fs::write(root.join(path), text).expect("write");
        write(
            "home.rs",
            "fn take(p: &Path) { fs::go(p); p.exists(); }\nfn go(files: &F) { take(q); }\n",
        );
        write(
            "other.rs",
            "fn take(p: &Path) { fs::go(p); p.exists(); }\nfn go() { take(q); home::take(q); }\n",
        );
        let recipe = parse(
            "r.toml",
            r#"
requires = "^1.28"
summary = "take takes the files"
edition = "2024"
bases = [{ under = "home.rs", base = "" }, { under = "", base = "home::" }]
steps = [
  { primitive = "add-leading-argument", functions = ["{base}take"], param = "files: &F", arg = "files", test_arg = "&Disk" },
  { primitive = "respell-leading-argument", functions = ["{base}take"], from = ["files"], to = "held", within = ["{base}go"] },
  { primitive = "redirect-calls", from = ["fs::go"], to = "files.go", within = ["{base}take"] },
  { primitive = "method-to-call", methods = ["exists"], to = "files.", within = ["{base}take"] },
]
"#,
        )
        .expect("the recipe");
        let host = batten_ambient::host::HostEnv::default();
        let ran = run(&host, &crate::fsio::disk::Disk, &recipe, &root, true).expect("a run");
        assert_eq!(ran.rewritten, 2);
        let read = |path: &str| crate::fsio::stream::source_text(root.join(path)).expect("read");
        assert_eq!(
            read("home.rs"),
            "fn take(files: &F, p: &Path) { files.go(p); files.exists(&p); }\nfn go(files: &F) { take(held, q); }\n"
        );
        assert_eq!(
            read("other.rs"),
            "fn take(p: &Path) { fs::go(p); p.exists(); }\nfn go() { take(q); home::take(files, q); }\n"
        );
    }

    /// Fails by: a non-candidate parsed (the lazy half gone), a dry run that
    /// writes, a real run that leaves the candidate, or a second run that
    /// still finds work (an applied recipe is its own regression test).
    #[test]
    fn a_recipe_parses_only_candidates_and_an_applied_one_is_current() {
        let root = crate::scratch::scratch("codemod-run-lazy");
        crate::gitwrite::init_on_main(&root).expect("make the repository");
        std::fs::write(root.join("hit.rs"), "fn f() { a::host::v(); }\n").expect("write");
        std::fs::write(root.join("miss.rs"), "fn g() {}\n").expect("write");
        let recipe = parse("r.toml", TOML).expect("the recipe");
        assert_eq!(literals(&recipe), ["host"]);
        let dry = run(
            &batten_ambient::host::HostEnv::default(),
            &crate::fsio::disk::Disk,
            &recipe,
            &root,
            false,
        )
        .expect("a dry run");
        assert_eq!((dry.scanned, dry.parsed, dry.rewritten), (2, 1, 1));
        assert_eq!(
            crate::fsio::stream::source_text(root.join("hit.rs")).expect("read"),
            "fn f() { a::host::v(); }\n",
            "a dry run writes nothing"
        );
        assert_eq!(
            run(
                &batten_ambient::host::HostEnv::default(),
                &crate::fsio::disk::Disk,
                &recipe,
                &root,
                true
            )
            .expect("a run")
            .rewritten,
            1
        );
        assert_eq!(
            crate::fsio::stream::source_text(root.join("hit.rs")).expect("read"),
            "fn f() { z::host::v(); }\n"
        );
        assert_eq!(
            run(
                &batten_ambient::host::HostEnv::default(),
                &crate::fsio::disk::Disk,
                &recipe,
                &root,
                false
            )
            .expect("again")
            .rewritten,
            0
        );
    }

    /// A RECIPE LISTS THE TREE UNDER THE RUN'S CEILING (26 Dec, CLOUD-2904).
    ///
    /// Fails by: `run` handing the listing the process slot instead of the
    /// environment it is handed. Inside a lap tree the listing is the index, so
    /// an untracked candidate is unseen; with the lap fenced off by the run's
    /// ceiling the directory is walked and the candidate found.
    #[test]
    fn a_recipe_lists_the_tree_under_the_runs_ceiling() {
        let open = batten_ambient::host::HostEnv::default().sealed();
        let top = crate::scratch::scratch("codemod-run-ceiling");
        let lap_tree = || -> anyhow::Result<std::path::PathBuf> {
            crate::gitwrite::init_on_main(&top)?;
            std::fs::write(top.join("seed"), "seed\n")?;
            crate::gitwrite::commit_paths(&top, &["seed".to_owned()], "seed")?;
            let head = crate::git::head_commit(&open, &top)?;
            let common = crate::git::git_dir(&open, &top)?;
            let lap = top.with_extension("lap");
            crate::gitwrite::link_detached(&open, &common, &lap, &head, "batten-lap-0")?;
            let marker = crate::git::Marker {
                state: "running".to_owned(),
                commit: head,
                owner: top.clone(),
            };
            crate::durable::replace(
                common
                    .join("worktrees/batten-lap-0")
                    .join(crate::git::MARKER),
                marker.line(),
            )?;
            std::fs::create_dir_all(lap.join("sub").join("deep"))?;
            std::fs::write(
                lap.join("sub").join("deep").join("hit.rs"),
                "fn f() { a::host::v(); }\n",
            )?;
            Ok(lap)
        };
        let Ok(lap) = lap_tree() else {
            panic!("premise: a lap tree is made");
        };
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            lap.join("sub").display().to_string(),
        );
        let recipe = parse("r.toml", TOML).expect("the recipe");
        let scanned_under = |env: &batten_ambient::host::HostEnv| {
            run(
                env,
                &crate::fsio::disk::Disk,
                &recipe,
                &lap.join("sub").join("deep"),
                false,
            )
            .expect("a dry run")
            .scanned
        };
        assert_eq!(
            scanned_under(&open),
            0,
            "the premise: an unfenced run lists the lap's index"
        );
        assert_eq!(
            scanned_under(&fenced),
            1,
            "the run's own ceiling leaves the directory walked"
        );
    }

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

    /// A recipe whose fixture's `after` rewrites again is refused before any
    /// file is read (AU19): a rewrite whose `to` contains its `from` doubles
    /// on every re-run, and the re-run is the proof a migration owes.
    ///
    /// Fails by: the recipe running, or refused as a plain fixture mismatch.
    #[test]
    fn a_recipe_that_rewrites_its_own_result_is_refused() {
        const DOUBLING: &str = "requires = \"^1.0\"\n\
            summary = \"s\"\n\
            edition = \"2024\"\n\
            roots = [\"src\"]\n\
            steps = [{ primitive = \"rewrite-paths\", from = \"get\", to = \"get(&f)\" }]\n\
            fixtures = [{ before = \"fn a() { h(&get) }\\n\", after = \"fn a() { h(&get(&f)) }\\n\" }]\n";
        let files = crate::fsio::memory::Memory::new();
        let recipe = parse("r.toml", DOUBLING).expect("parses");
        assert_eq!(
            run(
                &batten_ambient::host::HostEnv::default(),
                &files,
                &recipe,
                Path::new("/nonexistent"),
                false
            ),
            Err(NotRun::FixtureRewritesAgain(0))
        );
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
