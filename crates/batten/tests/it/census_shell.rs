//! `batten census shell` over the compiled binary (CLOUD-843).
//!
//! # The case the verb exists for: the census and the ban agree
//!
//! The retirement's rule is that every wave moves the census down, and the ban
//! (`shell-hygiene`'s `no-new-shell` preset module) is what refuses a wave that
//! moves it up. Since CLOUD-1994 both read one `[census.shell]` table, held at
//! load to the glob operators both matchers read alike, so they agree about WHERE
//! (bar `exempt` over a manifest or workflow, which only the census sets apart);
//! this tier proves they agree about WHAT. Two
//! readings of "a shell line" would make those claims able to disagree — a wave
//! could read as progress to one and as growth to the other. So the census does
//! not choose its own detection. Since CLOUD-2625 there is ONE detection,
//! `crate::shell::logic` on the parser's AST, which the census counts with and
//! hands the ban as `input.tree.shell`, so the two agree by construction; this
//! tier still proves they count the same over one fixture carrying every shape
//! either can see.
//!
//! **How a count is read out of a gate that only reports growth.** The ban fires
//! `task write refused` exactly when the head's count exceeds the base's. So for a
//! head the census counts at `c`, a base of `c` plain lines must NOT fire and a
//! base of `c - 1` MUST. Together those pin the ban's count of the head to exactly
//! `c` — equality through the gate's own predicate, with nothing parsed out of a
//! fingerprint. The workflow arm is the same argument over `step write refused`,
//! and the file arm compares the `shell place refused` pointers as a set.
//!
//! The exit assertion is **2** for a refusal throughout. The retiring shell corpus
//! spells a violation `1`; carrying that inversion in is the defect CLOUD-1718
//! names.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use common::{Fixture, git_in, run, stdout};

/// The row enabling the ban's preset.
const RULE: &str = "shell hygiene on";

/// The predicate the ban publishes, which its findings name.
const PREDICATE: &str = "shell write other";

/// The row enabling the preset, plus the census table both readings share.
///
/// No `[[verdict]]` row: the ban's classes are vendored by the preset, and a
/// consumer declaring them again is refused at load.
fn config() -> String {
    let mut text = String::from("version = 1\n");
    let _ = write!(
        text,
        "\n[[rule]]\nid = \"{RULE}\"\nkind = \"policy\"\nscope = \"tree\"\n\
         preset = \"shell-hygiene\"\n\
         base = \"origin/main\"\ndelta_sources = [\"**\"]\n\
         documents = [\"batten.toml\"]\n\
         line_sources = [\"mise.toml\", \".github/workflows/*.yml\", \"mise-tasks/**\", \".claude/hooks/**\"]\n\
         severity = \"deny\"\n\
         \n[census.shell]\n\
         workflows = [\".github/workflows/*.yml\"]\n\
         exempt = [\"install.sh\"]\n\
         \n[[census.shell.manifest]]\n\
         path = \"mise.toml\"\n\
         carrier = \"mise-task\"\n\
         unit = \"[tasks.\"\n"
    );
    text
}

/// A census-only configuration: `workflows` and one `mise-task` manifest.
fn census_only(workflows: &str) -> String {
    format!(
        "version = 1\n\
         \n[census.shell]\n\
         workflows = [{workflows}]\n\
         \n[[census.shell.manifest]]\n\
         path = \"mise.toml\"\n\
         carrier = \"mise-task\"\n\
         unit = \"[tasks.\"\n"
    )
}

/// A manifest whose one task carries `lines` plain body lines. Two or more are a
/// multi-command body and count one per line; ONE is a single plain command and
/// counts zero (CLOUD-2625).
fn plain_manifest(lines: usize) -> String {
    let mut text = String::from("[tasks.plain]\nrun = '''\n");
    for i in 0..lines {
        let _ = writeln!(text, "echo {i}");
    }
    text.push_str("'''\n");
    text
}

/// A workflow whose one step carries `lines` plain block lines, counted as
/// [`plain_manifest`]'s are.
fn plain_workflow(lines: usize) -> String {
    let mut text = String::from("name: ci\njobs:\n  a:\n    steps:\n      - run: |\n");
    for i in 0..lines {
        let _ = writeln!(text, "          echo {i}");
    }
    text.push_str("      - uses: x\n");
    text
}

/// Every shape either reading can see, and several it must not.
///
/// Counted: a `'''` body with a comment and a blank inside it; a `"""` body; a
/// one-liner with a pipe, one with a `VAR=` prefix and one with a `;`; an array's
/// shell entry; a one-liner BEFORE any task header (a lone line, which the ban
/// counts and attributes to no task); and one plain argv whose program runs an
/// inline script, `perl -e`, reached through the interpreter table (CLOUD-2626).
///
/// Not counted: a plain argv one-liner; `set -e`, which is one plain command to
/// the detector (CLOUD-2625); an array's plain entry; a body that closes on its
/// own opening line; a task with no shell; and a glob inside shell quotes, which
/// only a shell would expand and this one is told not to.
const TRICKY_MANIFEST: &str = "\
run = \"a | b\"

[tasks.body]
run = '''
# why this exists
set -e

echo one
'''

[tasks.dquote]
run = \"\"\"
echo two
echo three
\"\"\"

[tasks.pipe]
run = \"cargo build | tee log\"

[tasks.env]
run = \"FOO=1 cargo test\"

[tasks.semi]
run = \"cargo build; cargo test\"

[tasks.array]
run = [
  \"cargo build\",
  \"a && b\",
]

[tasks.argv]
run = \"cargo nextest run\"

[tasks.quoted-keyword]
run = \"set -e\"

[tasks.inline]
run = '''echo closed'''

[tasks.quoted-glob]
run = \"echo 'a*b'\"

[tasks.perl]
run = \"perl -e 'x'\"
";

/// Blocks by indentation with a comment and a blank inside, a folded block, a
/// one-liner with shell syntax, a single-command step, and a trigger that is not
/// a step.
const TRICKY_WORKFLOW: &str = "\
name: ci
on:
  workflow_run:
    workflows: [other]
jobs:
  a:
    steps:
      - run: |
          echo one

          # a comment
          echo two
      - name: folded
        run: >
          echo three
          echo four
      - run: mise run verify
      - run: a && b
      - uses: x
";

/// A repository whose `origin/main` carries `manifest` and `workflow`. The ban
/// ships inside the binary, so nothing else is installed.
fn repo(name: &str, manifest: &str, workflow: &str) -> PathBuf {
    Fixture::new(name)
        .config(&config())
        .file("mise.toml", manifest)
        .file(".github/workflows/ci.yml", workflow)
        .file("README.md", "x\n")
        .git()
        .base_commit()
        .build()
}

/// Commit the tricky head over whatever the base carried: the manifest, the
/// workflow, and one shell file of each kind the ban can see.
fn tricky_head(dir: &Path) {
    common::write(dir, "mise.toml", TRICKY_MANIFEST);
    common::write(dir, ".github/workflows/ci.yml", TRICKY_WORKFLOW);
    common::write(
        dir,
        "scripts/deploy.sh",
        "#!/bin/sh\n# comment\n\necho deploy\n",
    );
    common::write(dir, "tests/a.bats", "@test \"x\" {\n  true\n}\n");
    common::write(
        dir,
        "mise-tasks/run-thing",
        "#!/usr/bin/env bash\nset -e\necho thing\n",
    );
    common::write(
        dir,
        "mise-tasks/helper.py",
        "#!/usr/bin/env python3\nprint(1)\n",
    );
    common::write(dir, "install.sh", "#!/bin/sh\necho install\n");
    crate::common::commit_all(dir, "the change");
}

/// The ban's refusals as `(path, line)` pointers, read off `-J`.
fn ban(dir: &Path) -> (Option<i32>, Vec<(String, Option<u64>)>) {
    let output = run(dir, &["check", "-J", "--rule", RULE]);
    let report: batten_facts::json::Value = batten_facts::json::from_str(&stdout(&output)).unwrap();
    let found = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == PREDICATE)
        .map(|finding| {
            (
                finding["path"].as_str().unwrap_or_default().to_owned(),
                finding["line"].as_u64(),
            )
        })
        .collect();
    (output.status.code(), found)
}

/// The census's `-J` document.
fn census(dir: &Path) -> batten_facts::json::Value {
    let output = run(dir, &["census", "shell", "-J"]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    batten_facts::json::from_str(&stdout(&output)).unwrap()
}

fn total(document: &batten_facts::json::Value, key: &str) -> usize {
    usize::try_from(document["totals"][key].as_u64().unwrap()).unwrap()
}

#[test]
fn the_census_counts_the_fixture_as_the_shapes_say() {
    // The census's own reading, pinned first so the agreement cases below compare
    // against a number a reader can check by hand: the manifest carries
    // 1 lone + 2 (body) + 2 (dquote) + 1 + 1 + 1 + 1 (array) + 1 (perl) = 10
    // shell lines, the workflow 2 + 2 + 1 = 5, and the shell files 1 + 3 + 2 = 6
    // code lines (a shebang is a comment), with `install.sh` apart. Re-pinned on
    // the AST detector (CLOUD-2625): the two bodies are multi-command, the
    // folded block is two source lines, and `quoted-glob` counts 0 — its `*` is
    // inside shell quotes. `perl` counts 1 through the interpreter table
    // (CLOUD-2626): one plain argv, and an inline script. The `array` unit's
    // 1 is the `mise-task` carrier's list form (CLOUD-2627): a mise `run` array
    // is a list of shell strings, so `a && b` counts; read as argv it would not.
    let dir = repo("census-counted", &plain_manifest(1), &plain_workflow(1));
    tricky_head(&dir);
    let document = census(&dir);
    assert_eq!(total(&document, "manifests"), 10, "{document}");
    assert_eq!(total(&document, "steps"), 5, "{document}");
    assert_eq!(total(&document, "files"), 6, "{document}");
    assert_eq!(total(&document, "exempt"), 1, "{document}");
    assert_eq!(total(&document, "total"), 21, "{document}");
    let exempt: Vec<&str> = document["exempt"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["path"].as_str().unwrap())
        .collect();
    assert_eq!(exempt, ["install.sh"]);
}

#[test]
fn a_linked_worktree_is_measured_and_not_the_main_checkout_beside_it() {
    // The files a census counts are the ones this BRANCH changes, so a linked
    // worktree must read its own. Rooted on the repository's common dir instead,
    // a retirement package's worktree reported its base's census unchanged
    // while every unit it retired was gone from its tree — the measurement a
    // wave's "moved down" claim rests on, silently taken from the wrong tree.
    let dir = repo("census-worktree", &plain_manifest(1), &plain_workflow(1));
    let base = census(&dir);
    let linked = dir.with_file_name(format!(
        "{}-linked",
        dir.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&linked);
    git_in(
        &dir,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "change",
            linked.to_str().unwrap(),
        ],
    );
    tricky_head(&linked);
    let measured = census(&linked);
    assert_eq!(total(&measured, "manifests"), 10, "{measured}");
    assert_ne!(
        total(&base, "manifests"),
        10,
        "the main checkout still carries the base manifest, so the two must differ: {base}"
    );
    assert_eq!(
        census(&dir)["totals"],
        base["totals"],
        "and the main checkout's own census is unmoved by its sibling"
    );
}

#[test]
fn the_ban_counts_the_manifest_exactly_as_the_census_does() {
    // Equality through the gate's own predicate — see the module header. Ten is
    // the census's count, pinned by the case above.
    let at = repo(
        "census-agree-manifest-at",
        &plain_manifest(10),
        &plain_workflow(5),
    );
    tricky_head(&at);
    let (_, found) = ban(&at);
    assert!(
        !found.contains(&("mise.toml".to_owned(), None)),
        "a base of 10 plain lines is not exceeded, so the ban counts the head at 10 or fewer: \
         {found:?}"
    );

    let under = repo(
        "census-agree-manifest-under",
        &plain_manifest(9),
        &plain_workflow(5),
    );
    tricky_head(&under);
    let (code, found) = ban(&under);
    assert_eq!(code, Some(2), "{found:?}");
    assert!(
        found.contains(&("mise.toml".to_owned(), None)),
        "a base of 9 is exceeded, so the ban counts the head at 10 or more: {found:?}"
    );
}

#[test]
fn the_ban_counts_the_workflow_exactly_as_the_census_does() {
    let at = repo(
        "census-agree-workflow-at",
        &plain_manifest(9),
        &plain_workflow(5),
    );
    tricky_head(&at);
    let (_, found) = ban(&at);
    assert!(
        !found.contains(&(".github/workflows/ci.yml".to_owned(), None)),
        "a base of 5 block lines is not exceeded: {found:?}"
    );

    let under = repo(
        "census-agree-workflow-under",
        &plain_manifest(9),
        &plain_workflow(4),
    );
    tricky_head(&under);
    let (code, found) = ban(&under);
    assert_eq!(code, Some(2), "{found:?}");
    assert!(
        found.contains(&(".github/workflows/ci.yml".to_owned(), None)),
        "a base of 4 is exceeded: {found:?}"
    );
}

#[test]
fn the_tasks_the_ban_says_gained_shell_are_the_units_the_census_names() {
    // The per-task half: every unit the census names is a task the ban says
    // gained shell (the base's only task is `plain`), and the lone line before
    // any header is counted by both and attributed to no task by either.
    let dir = repo("census-agree-tasks", &plain_manifest(9), &plain_workflow(5));
    tricky_head(&dir);
    let (_, found) = ban(&dir);
    let gained: BTreeSet<u64> = found
        .iter()
        .filter(|(path, line)| path == "mise.toml" && line.is_some())
        .filter_map(|(_, line)| *line)
        .collect();
    let document = census(&dir);
    let units: BTreeSet<u64> = document["manifests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry.get("unit").is_some())
        .map(|entry| entry["line"].as_u64().unwrap())
        .collect();
    assert_eq!(gained, units, "{found:?} / {document}");
    let names: BTreeSet<&str> = document["manifests"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["unit"].as_str())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from(["array", "body", "dquote", "env", "perl", "pipe", "semi"])
    );
    assert!(
        document["manifests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry.get("unit").is_none() && entry["line"] == 1),
        "the lone line before any header stands alone: {document}"
    );
}

#[test]
fn the_files_the_ban_refuses_are_the_files_the_census_counts() {
    let dir = repo("census-agree-files", &plain_manifest(9), &plain_workflow(5));
    tricky_head(&dir);
    let (_, found) = ban(&dir);
    let refused: BTreeSet<String> = found
        .iter()
        .filter(|(path, line)| {
            line.is_none() && path != "mise.toml" && !path.starts_with(".github/")
        })
        .map(|(path, _)| path.clone())
        .collect();
    let document = census(&dir);
    let counted: BTreeSet<String> = document["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["path"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(refused, counted, "{found:?} / {document}");
    assert!(
        !counted.contains("mise-tasks/helper.py"),
        "a shebang naming another language is not shell"
    );
}

#[test]
fn the_pointer_lines_carry_no_body() {
    // Pointer-only (rule 4): a path, a line, a unit's declared name and a count.
    let dir = repo("census-pointer", &plain_manifest(1), &plain_workflow(1));
    tricky_head(&dir);
    let output = run(&dir, &["census", "shell"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    for body in ["echo", "cargo", "tee log", "FOO=1", "set -e", "@test"] {
        assert!(!text.contains(body), "{body} leaked: {text}");
    }
    assert!(text.contains("mise.toml:3 unit body 2\n"), "{text}");
    assert!(
        text.contains(".github/workflows/ci.yml:8 step 2\n"),
        "{text}"
    );
    assert!(text.contains("scripts/deploy.sh file 1\n"), "{text}");
    assert!(text.contains("install.sh exempt 1\n"), "{text}");
    assert!(
        text.ends_with("total 21 manifests=10 steps=5 files=6 exempt=1\n"),
        "{text}"
    );
}

#[test]
fn an_undeclared_census_is_a_usage_error_never_a_zero() {
    let dir = Fixture::new("census-undeclared")
        .config("version = 1\n")
        .file("run.sh", "echo x\n")
        .git()
        .base_commit()
        .build();
    let output = run(&dir, &["census", "shell", "-J"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "no document for nothing declared");
}

#[test]
fn an_inert_manifest_row_is_refused_at_load() {
    let dir = Fixture::new("census-inert")
        .config("version = 1\n\n[[census.shell.manifest]]\npath = \"m.toml\"\nkeys = []\n")
        .git()
        .base_commit()
        .build();
    assert_eq!(run(&dir, &["census", "shell"]).status.code(), Some(1));
}

/// CLOUD-2627: a row names its command fields by `carrier` or by `keys`,
/// never both and never neither.
#[test]
fn a_manifest_row_naming_both_or_neither_of_carrier_and_keys_is_refused_at_load() {
    for (name, row) in [
        ("census-both", "carrier = \"mise-task\"\nkeys = [\"run\"]\n"),
        ("census-neither", "unit = \"[tasks.\"\n"),
    ] {
        let dir = Fixture::new(name)
            .config(&format!(
                "version = 1\n\n[[census.shell.manifest]]\npath = \"m.toml\"\n{row}"
            ))
            .file("m.toml", "[tasks.a]\nrun = \"a | b\"\n")
            .git()
            .base_commit()
            .build();
        let output = run(&dir, &["census", "shell", "-J"]);
        assert_eq!(output.status.code(), Some(1), "{name}");
        assert!(
            output.stdout.is_empty(),
            "{name}: no document for a refused row"
        );
    }
}

/// A composite action's `run:` steps are `gha-run` steps: counted where a
/// workflow glob names the action's file, and not where none does.
#[test]
fn a_composite_actions_steps_are_counted_only_where_declared() {
    const ACTION: &str = "\
name: x
runs:
  using: composite
  steps:
    - name: install
      shell: bash
      run: |
        curl -fsSL https://example.invalid/x | tar -x
        echo done
    - name: plain
      shell: bash
      run: cargo build
";
    for (name, workflows, steps) in [
        ("census-action-declared", "\"action.yml\"", 2),
        ("census-action-undeclared", "", 0),
    ] {
        let dir = Fixture::new(name)
            .config(&census_only(workflows))
            .file("mise.toml", "[tasks.a]\nrun = \"cargo build\"\n")
            .file("action.yml", ACTION)
            .git()
            .base_commit()
            .build();
        let document = census(&dir);
        assert_eq!(total(&document, "steps"), steps, "{name}: {document}");
        let lines: Vec<u64> = document["steps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["path"] == "action.yml")
            .map(|entry| entry["line"].as_u64().unwrap())
            .collect();
        let expected: &[u64] = if steps > 0 { &[7] } else { &[] };
        assert_eq!(lines, expected, "{name}: {document}");
    }
}

/// A mise task's own `shell =` changes which shell runs `run`, never whether
/// one does: a one-word `run` under it is still the detector's to judge.
#[test]
fn a_mise_tasks_shell_override_is_still_read_through_the_detector() {
    let dir = Fixture::new("census-mise-shell")
        .config(&census_only(""))
        .file(
            "mise.toml",
            "[tasks.word]\nshell = \"bash -c\"\nrun = \"$CMD\"\n\
             \n[tasks.plain]\nshell = \"bash -c\"\nrun = \"cargo\"\n",
        )
        .git()
        .base_commit()
        .build();
    let document = census(&dir);
    assert_eq!(total(&document, "manifests"), 1, "{document}");
    let units: Vec<&str> = document["manifests"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["unit"].as_str())
        .collect();
    assert_eq!(units, ["word"], "{document}");
}

#[test]
fn the_census_is_byte_stable() {
    let dir = repo("census-stable", &plain_manifest(1), &plain_workflow(1));
    tricky_head(&dir);
    let first = run(&dir, &["census", "shell", "-J"]).stdout;
    let second = run(&dir, &["census", "shell", "-J"]).stdout;
    assert_eq!(first, second);
}

/// THIS REPOSITORY'S BAN READS THE CENSUS'S OWN DECLARATION. There used to be a
/// second exempt list inside the ban's module, pinned equal to this table's;
/// since CLOUD-1994 the ban reads this table, so the property to hold is that
/// the enabling row hands it over at all. `shell_banned.rs` pins the exempt set
/// itself, and that every declared home is a line source.
#[test]
fn this_repositorys_ban_reads_the_census_declaration() {
    let authority: toml::Value = toml::from_str(
        &batten::fsio::stream::source_text(common::committed_config_file("census_shell")).unwrap(),
    )
    .unwrap();
    let row = authority["rule"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule.get("preset").and_then(toml::Value::as_str) == Some("shell-hygiene"))
        .expect("this repository enables the shell-hygiene preset");
    let documents: BTreeSet<&str> = row["documents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert!(documents.contains("batten.toml"), "{documents:?}");
    assert!(
        authority["census"]["shell"]["exempt"].as_array().is_some(),
        "the census declares the exempt set the ban reads"
    );
}

/// The real tree, under its own declaration: the census answers, and every
/// exempt file it names is one the ban exempts.
#[test]
fn this_repositorys_own_census_answers() {
    let output = common::run(common::committed_repo(), &["census", "shell", "-J"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: batten_facts::json::Value =
        batten_facts::json::from_str(&stdout(&output)).unwrap();
    assert!(
        document["exempt"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "completions/batten.bash"),
        "{document}"
    );
}

/// A generated row's `check` is `<test file>::<test name>` with BOTH halves
/// non-empty AND free of whitespace. Fails by: a half passing on one of the
/// two conditions alone.
#[test]
fn a_generated_check_needs_both_halves_bare_and_present() {
    use batten::config_model::check_parts;
    assert_eq!(check_parts("it/a.rs::holds"), Some(("it/a.rs", "holds")));
    assert_eq!(
        check_parts("it/a b.rs::holds"),
        None,
        "whitespace in the file"
    );
    assert_eq!(
        check_parts("it/a.rs::holds it"),
        None,
        "whitespace in the name"
    );
    assert_eq!(check_parts("::holds"), None, "an empty file");
    assert_eq!(check_parts("it/a.rs::"), None, "an empty name");
}
