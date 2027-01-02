//! The restructuring tools a recipe is not: `impl-plan`, `fix`, `file`,
//! `levels` and `suggest`. A named recipe is `batten codemod run <name>`.
//!
//! `cargo run --release -q -p batten-codemods --example codemod -- <tool> …`.
//! Prints counts and pointers only, never the diff.

use batten_codemods as recipe;

fn main() -> std::io::Result<()> {
    let mut out = batten::exec::stdout();
    let mut args = std::env::args().skip(1);
    let asked = args.next().unwrap_or_default();
    // `impl-plan <src>`: one pointer per impl `move-impl-home` would weigh,
    // written nowhere. The evidence for choosing a remedy per impl.
    if asked == "impl-plan" {
        return run_impl_plan(&mut out, args.next());
    }
    // `fix <package>…`: apply rustc's machine-applicable suggestions to a
    // fixpoint, imports decided per build and per package
    // (`batten_codemods::fix`).
    // `lint <package>…`: the same, over clippy's suggestions as well.
    if asked == "fix" || asked == "lint" {
        let verb = if asked == "lint" { "clippy" } else { "check" };
        let scope: Vec<String> = args.collect();
        return run_fix(&mut out, verb, &scope);
    }
    // `levels [src]` and `suggest [src] [n]`: the module graph's structure,
    // as counts and module names (Lakos levels, propagation cost, and the
    // edges whose cut shrinks the largest cycle).
    // `file <recipe> [root]`: a recipe FILE (any data language its
    // extension names), schema- and version-checked, over every `.rs` under
    // `root`. Pointers only: files rewritten, files refused.
    if asked == "file" {
        let recipe_path = std::path::PathBuf::from(args.next().unwrap_or_default());
        let root = args.next().unwrap_or_else(|| String::from("crates"));
        return run_file(&mut out, &recipe_path, std::path::Path::new(&root));
    }
    // `census <root> <call>…`: each whole-file read under `root` spelled as one
    // of the calls, classed by its first consumer (S1). Counts per class, and
    // the pointer list written to `target/census/reads.txt`.
    if asked == "census" {
        let root = std::path::PathBuf::from(args.next().unwrap_or_else(|| String::from("crates")));
        let calls: Vec<String> = args.collect();
        return run_census(&mut out, &root, &calls);
    }
    if asked == "levels" || asked == "suggest" {
        return run_graph(&mut out, &asked, &mut args);
    }
    // A NAMED RECIPE IS `batten codemod run <name>` (#1276): the Rust-coded
    // registry this driver ran is retired; recipes are data.
    writeln!(
        out,
        "usage: codemod impl-plan|fix|lint|file|levels|suggest …; a named recipe is `batten codemod run <name>`"
    )
}

/// `impl-plan [src]`: one pointer per impl `move-impl-home` would weigh,
/// written nowhere. The evidence for choosing a remedy per impl.
fn run_impl_plan(out: &mut impl std::io::Write, src: Option<String>) -> std::io::Result<()> {
    let src = src.unwrap_or_else(|| String::from("crates/batten/src"));
    let root = std::path::Path::new(".");
    let files: std::collections::BTreeMap<String, String> = walk(&root.join(&src))
        .into_iter()
        .filter_map(|path| {
            let text = batten::fsio::stream::source_text(&path).ok()?;
            let key = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            Some((key, text))
        })
        .collect();
    for line in batten::module_graph::impl_plan(&src, &files) {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// `levels [src]` and `suggest [src] [n]`: the module graph's structure, as
/// counts and module names (Lakos levels, propagation cost, and the edges
/// whose cut shrinks the largest cycle).
fn run_graph(
    out: &mut impl std::io::Write,
    asked: &str,
    args: &mut impl Iterator<Item = String>,
) -> std::io::Result<()> {
    let src = args
        .next()
        .unwrap_or_else(|| String::from("crates/batten/src"));
    let graph = batten::module_graph::read(&batten::fsio::disk::Disk, std::path::Path::new(&src))
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    if asked == "levels" {
        let levels = graph.levels();
        let top = levels.values().max().copied().unwrap_or(0);
        writeln!(
            out,
            "levels: {} module(s), {top} level(s), largest component {}, propagation cost {:.1}%",
            levels.len(),
            graph.largest_component(),
            graph.propagation_cost()
        )?;
        for level in 1..=top {
            let count = levels.values().filter(|at| **at == level).count();
            writeln!(out, "level {level}: {count}")?;
        }
        return Ok(());
    }
    let shown: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(20);
    let largest = graph.largest_component();
    for (from, to, left) in graph.cut_ranking().into_iter().take(shown) {
        writeln!(
            out,
            "{from} -> {to}: largest component {left} (now {largest})"
        )?;
    }
    Ok(())
}

/// The most passes `fix` runs: each pass is two `cargo check`s, and a
/// suggestion that keeps reappearing must not loop forever.
const FIX_PASSES: usize = 8;

/// `cargo check` over `units` (`--lib --bins` or `--tests --examples
/// --benches`) plus the caller's `scope`, as cargo's JSON stream.
fn check_stream(verb: &[&str], units: &[&str], scope: &[String]) -> std::io::Result<String> {
    use batten::capture::Streamed as _;
    let mut command = batten_ambient::process::command(&batten_ambient::process::Program::Cargo);
    let output = command
        .args(verb)
        .args(["--message-format", "json"])
        .args(units)
        .args(scope)
        .streamed_output()?;
    let stream = String::from_utf8_lossy(&output.stdout).into_owned();
    // Could-not-look, never "nothing to fix" (`recipe::fix::read_nothing`).
    if recipe::fix::read_nothing(output.status.success(), &stream) {
        return Err(std::io::Error::other(format!(
            "cargo {} exited {} with no compiler message; nothing was read, nothing applied",
            verb.join(" "),
            output.status
        )));
    }
    Ok(stream)
}

/// Plan and apply passes of `verb` (`check` or `clippy`) until one changes
/// nothing; one count line per pass. The unit-test stream is always the
/// compiler's: it decides imports, and clippy reads that unit under `--tests`.
fn run_fix(out: &mut impl std::io::Write, verb: &str, scope: &[String]) -> std::io::Result<()> {
    let read = |path: &str| batten::fsio::stream::source_text(path).ok();
    // No package named means no stream is read, which printed "applied 0" as if
    // the workspace had been judged clean.
    if scope.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "fix needs at least one package: `fix <package>…`",
        ));
    }
    let texts = |keep: &dyn Fn(&std::path::Path) -> bool| {
        walk_matching(std::path::Path::new("crates"), keep)
            .into_iter()
            .map(|path| path.to_string_lossy().into_owned())
            .filter_map(|path| read(&path).map(|text| (path, text)))
            .collect()
    };
    let ours = batten::item_index::Index::new(
        &texts(&|path| path.extension().is_some_and(|ext| ext == "rs")),
        &texts(&|path| path.ends_with("Cargo.toml")),
    );
    for pass in 1..=FIX_PASSES {
        // PER PACKAGE, EACH STREAM FILTERED TO THAT PACKAGE'S OWN MESSAGES.
        // `check --profile test` does not set `cfg(test)`; `test --no-run
        // --bins` and any `--workspace` build compile a library non-test as a
        // dependency, so its warnings repeat in the test stream. Measured on
        // the third real run: unit-test held 8 `unused_imports` to non-test's
        // 5, and `VerdictProgram` and `Applicability` were deleted again. In
        // `test --no-run --lib -p P` filtered to `P`, the only unit of `P` is
        // its library test unit.
        let (mut non_test, mut unit_test, mut other) =
            (String::new(), String::new(), String::new());
        for package in scope {
            let only = ["-p".to_owned(), package.clone()];
            let pick = |stream: String| recipe::fix::only_package(&stream, package);
            non_test.push_str(&pick(check_stream(&[verb], &["--lib"], &only)?));
            unit_test.push_str(&pick(check_stream(
                &["test", "--no-run"],
                &["--lib"],
                &only,
            )?));
            other.push_str(&pick(check_stream(
                &[verb],
                &["--bins", "--tests", "--examples", "--benches"],
                &only,
            )?));
        }
        let streams = recipe::fix::Streams {
            non_test: &non_test,
            unit_test: &unit_test,
            other: &other,
        };
        // Each stream's `unused_imports` count, so a stream that is empty or
        // carries another unit's warnings shows in the output, not in a
        // deleted import.
        let unused = |stream: &str| stream.matches("\"unused_imports\"").count();
        writeln!(
            out,
            "fix pass {pass} streams: non-test {}, unit-test {}, other {}",
            unused(&non_test),
            unused(&unit_test),
            unused(&other)
        )?;
        let mut plan = recipe::fix::plan(streams, &read);
        // A `_` arm over an enum of ours takes the variants clippy names; one
        // over another crate's is a person's decision, so it is pointed at.
        let arms = recipe::arms::arms(streams, &|name| ours.declares(name));
        for (path, suggestions) in arms.edits {
            plan.edits.entry(path).or_default().extend(suggestions);
        }
        for at in &arms.foreign {
            writeln!(out, "wildcard over a foreign enum: {at}")?;
        }
        // A build that does not compile is not one to edit (`recipe::fix::may_apply`).
        if !recipe::fix::may_apply(&plan) {
            writeln!(
                out,
                "fix pass {pass}: applied 0, refused all, errors {}",
                plan.errors
            )?;
            return Err(std::io::Error::other(format!(
                "the build carries {} compile error(s); fix them first, nothing was applied",
                plan.errors
            )));
        }
        let (mut applied, mut refused) = (0_usize, 0_usize);
        for (path, suggestions) in &plan.edits {
            let written = read(path)
                .and_then(|text| recipe::fix::apply(&text, suggestions).ok())
                .is_some_and(|text| {
                    batten::durable::replace(std::path::Path::new(path), text).is_ok()
                });
            if written {
                applied += suggestions.len();
            } else {
                refused += 1;
            }
        }
        writeln!(
            out,
            "fix pass {pass}: applied {applied}, gated {}, left {}, refused {refused}, errors {}",
            plan.gated, plan.left, plan.errors
        )?;
        if applied == 0 {
            return Ok(());
        }
    }
    writeln!(out, "fix: stopped after {FIX_PASSES} passes")
}

/// Every `.rs` file under `dir`, fixtures and build output excluded: a fixture
/// is input data some case reads byte for byte, never code to migrate.
/// `census`: counts per [`batten::codemod::ReadUse`], pointers to a file.
fn run_census(
    out: &mut dyn std::io::Write,
    root: &std::path::Path,
    calls: &[String],
) -> std::io::Result<()> {
    use std::fmt::Write as _;
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    let mut pointers = String::new();
    for path in walk(root) {
        let Ok(source) = batten::fsio::stream::source_text(&path) else {
            continue;
        };
        for (at, class) in
            batten::codemod::read_uses(&source, batten::codemod::Edition::E2024, &calls)
        {
            let line = source[..at].matches('\n').count() + 1;
            let class = format!("{class:?}");
            let _ = writeln!(pointers, "{}:{line} {class}", path.display());
            *counts.entry(class).or_default() += 1;
        }
    }
    let list = std::path::Path::new("target/census/reads.txt");
    if let Some(parent) = list.parent() {
        std::fs::create_dir_all(parent)?;
    }
    batten::durable::replace(list, pointers)?;
    for (class, count) in &counts {
        writeln!(out, "{class} {count}")?;
    }
    writeln!(out, "pointers {}", list.display())
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    walk_matching(dir, &|path| path.extension().is_some_and(|ext| ext == "rs"))
}

/// Every file under `dir` that `keep` accepts, skipping fixtures, build
/// output and hidden directories.
fn walk_matching(
    dir: &std::path::Path,
    keep: &dyn Fn(&std::path::Path) -> bool,
) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !path.file_name().is_some_and(|name| {
                name == "fixtures" || name == "target" || name.to_string_lossy().starts_with('.')
            }) {
                found.extend(walk_matching(&path, keep));
            }
        } else if keep(&path) {
            found.push(path);
        }
    }
    found
}

/// A recipe FILE over every `.rs` under `root`: parsed by its extension,
/// checked against the schema and its declared version, then applied.
fn run_file(
    out: &mut impl std::io::Write,
    recipe_path: &std::path::Path,
    root: &std::path::Path,
) -> std::io::Result<()> {
    let spelled = recipe_path.to_string_lossy();
    let text = batten::fsio::stream::source_text(recipe_path)?;
    let chosen = match batten::codemod_recipe::parse(&spelled, &text) {
        Ok(chosen) => chosen,
        Err(refusal) => {
            writeln!(out, "{spelled}: not a recipe ({refusal:?})")?;
            return Ok(());
        }
    };
    // A recipe whose own decoys do not rewrite to their `after` edits nothing.
    for fixture in &chosen.fixtures {
        let produced = batten::codemod_recipe::apply(&chosen, &fixture.before);
        if produced.as_deref().ok() != Some(fixture.after.as_str()) {
            // WHERE IT DIFFERS, so a refused recipe is fixed from its output and
            // not by guessing: the first line the rewrite and `after` disagree on.
            let first = produced.as_ref().ok().and_then(|text| {
                text.lines()
                    .zip(fixture.after.lines())
                    .enumerate()
                    .find(|(_, (got, want))| got != want)
                    .map(|(at, (got, want))| (at + 1, got.to_owned(), want.to_owned()))
            });
            match (produced, first) {
                (Err(refusal), _) => {
                    writeln!(out, "{spelled}: fixture refused ({refusal:?})")?;
                }
                (Ok(_), Some((line, got, want))) => writeln!(
                    out,
                    "{spelled}: fixture refused at after:{line}: got {got:?}, want {want:?}"
                )?,
                (Ok(_), None) => writeln!(out, "{spelled}: fixture refused (line counts differ)")?,
            }
            return Ok(());
        }
    }
    let (mut read, mut rewritten, mut refused) = (0_usize, 0_usize, 0_usize);
    for path in walk(root) {
        if batten::codemod_recipe::skips(&chosen, &path.to_string_lossy()) {
            continue;
        }
        let Ok(source) = batten::fsio::stream::source_text(&path) else {
            refused += 1;
            continue;
        };
        read += 1;
        match batten::codemod_recipe::apply(&chosen, &source) {
            Ok(edited) if edited != source => {
                if batten::durable::replace(&path, edited).is_ok() {
                    rewritten += 1;
                } else {
                    refused += 1;
                }
            }
            Ok(_) => {}
            Err(_) => refused += 1,
        }
    }
    writeln!(
        out,
        "{spelled}: files read {read}, rewritten {rewritten}, refused {refused}"
    )
}
