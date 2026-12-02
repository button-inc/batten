//! The lap held to its change scenarios (CLOUD-2982): each case runs the lap's
//! gate over a fixture repository and reads the lap's own closing counts line,
//! `lap ran <s> step(s), <c> case(s), <m> mutant(s); answered <a> step(s), <r> red`.
//!
//! The gate is the fixture's real `batten step graph run lap` over four keyed
//! `[[step]]` rows (`fmt`, `pin`, `test`, `mutants`), so what re-runs is decided
//! by the step keys, never by the harness. Each case asserts its counts are
//! within that scenario's fixture ceiling; the exact line only where the target
//! already holds at this tip (cold and a).
//!
//! The steps are shell commands, so this fixture counts steps; its case and
//! mutant counts are zero until a fixture step runs a journaled suite.

use std::path::{Path, PathBuf};
use std::process::Output;

use crate::common::{self, stderr, stdout};

/// Steps a b lap (the same commit again) may run.
const CEILING_B: u64 = 0;
/// Steps a c lap (one `//` line in `src`) may run: `fmt`, `test` and `mutants`
/// re-key at this tip, since a row is keyed by its inputs' blobs (Q3).
const CEILING_C: u64 = 3;
/// Steps an e lap (one field of the `[[rule]]` row) may run: `fmt` alone keys
/// on the `rule` table.
const CEILING_E: u64 = 1;
/// Steps a p lap (the `engine` line) may run: no row sees the pin at this tip
/// (Q3), so none re-runs.
const CEILING_P: u64 = 0;

/// The a / cold line: every step runs, nothing is answered.
const COLD: &str = "lap ran 4 step(s), 0 case(s), 0 mutant(s); answered 0 step(s), 0 red";

/// The all-zero line a path that ran nothing prints.
const NOTHING: &str = "lap ran 0 step(s), 0 case(s), 0 mutant(s); answered 0 step(s), 0 red";

/// One `[[step]]` row of group `lap`: an always-green command over `inputs`,
/// keyed by `config` (a `batten step config -- <table>` view).
fn row(id: &str, inputs: &[&str], config: &str, after: &[&str]) -> String {
    let list = |items: &[&str]| {
        items
            .iter()
            .map(|item| format!("\"{item}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "[[step]]\nid = \"{id}\"\ngroup = \"lap\"\nrun = [\"sh\", \"-c\", \"exit 0\"]\n\
         inputs = [{}]\ntools = [[\"batten\", \"step\", \"config\", \"--\", \"{config}\"]]\n\
         depends_on = [{}]\n\n",
        list(inputs),
        list(after)
    )
}

/// The Q3 fixture's rows.
fn rows() -> String {
    [
        row("fmt", &["src"], "rule", &[]),
        row("pin", &["Cargo.toml"], "engine", &[]),
        row("test", &["src", "tests"], "step", &["fmt"]),
        row("mutants", &["src", "tests"], "step", &["test"]),
    ]
    .concat()
}

/// The Q2 fixture's rows: `fmt` and `test` read `src`, `mutants` reads
/// `tests`, `pin` reads `Cargo.toml`.
fn breach_rows() -> String {
    [
        row("fmt", &["src"], "rule", &[]),
        row("pin", &["Cargo.toml"], "engine", &[]),
        row("test", &["src"], "rule", &["fmt"]),
        row("mutants", &["tests"], "rule", &["test"]),
    ]
    .concat()
}

const RULE: &str = "[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.md\"\n\
                    pattern = \"TODO\"\nseverity = \"warn\"\nscope = \"tree\"\n\n";

/// A fixture repository: a crate with two functions and four tests, a
/// `batten.toml` carrying `head`, the rule and `rows`, committed on `main`.
fn fixture(name: &str, rows: &str, head: &str) -> PathBuf {
    let dir = common::scratch(&format!("lap-scenarios-{name}")).join("repo");
    common::write(
        &dir,
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
    );
    common::write(
        &dir,
        "src/lib.rs",
        "pub fn f1() -> u8 {\n    1\n}\n\npub fn f2() -> u8 {\n    2\n}\n",
    );
    common::write(
        &dir,
        "tests/t.rs",
        "#[test]\nfn t1() { assert_eq!(fixture::f1(), 1); }\n\
         #[test]\nfn t2() { assert!(fixture::f1() > 0); }\n\
         #[test]\nfn t3() { assert_eq!(fixture::f2(), 2); }\n\
         #[test]\nfn t4() { assert!(fixture::f2() > 1); }\n",
    );
    common::write(&dir, ".gitignore", "target/\n");
    common::write(
        &dir,
        "batten.toml",
        &format!("version = 1\n{head}\n{RULE}{rows}"),
    );
    common::init_repo(&dir);
    common::git_in(&dir, &["checkout", "-qB", "main"]);
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-qm", "init"]);
    dir
}

/// Replace `from` with `to` in `path` and commit it.
fn edit(dir: &Path, path: &str, from: &str, to: &str) {
    let full = dir.join(path);
    let text = std::fs::read_to_string(&full).expect("read the fixture file");
    assert!(text.contains(from), "{path} carries {from:?}");
    std::fs::write(&full, text.replacen(from, to, 1)).expect("write the fixture file");
    common::git_in(dir, &["commit", "-qam", "edit"]);
}

/// The binary's directory first on `PATH`, so the rows' `batten` tools resolve
/// to the engine under test.
fn path_with_batten() -> String {
    let bin = Path::new(env!("CARGO_BIN_EXE_batten"))
        .parent()
        .expect("the binary's directory")
        .display()
        .to_string();
    format!("{bin}:{}", std::env::var("PATH").unwrap_or_default())
}

/// `batten land verify` with `$LAND_VERIFY` set to `gate`, `$LAND_VERIFY_RECEIPT`
/// unset (N1), and no forge to reach.
fn verify(dir: &Path, gate: Option<&str>) -> Output {
    let mut command = common::batten();
    command
        .args(["land", "verify"])
        .env("PATH", path_with_batten())
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .current_dir(dir);
    match gate {
        Some(gate) => command.env("LAND_VERIFY", gate),
        None => command.env_remove("LAND_VERIFY"),
    };
    command.streamed_output().expect("run batten land verify")
}

/// One lap's gate: the fixture's own step graph.
fn lap(dir: &Path) -> Output {
    let gate = format!("{} step graph run lap", env!("CARGO_BIN_EXE_batten"));
    verify(dir, Some(&gate))
}

/// The lap's closing line.
fn closing(out: &Output) -> String {
    stdout(out)
        .lines()
        .find(|line| line.starts_with("lap ran "))
        .unwrap_or_else(|| panic!("no closing line: {}{}", stdout(out), stderr(out)))
        .to_owned()
}

/// The counts the closing line carries: (steps, cases, mutants, answered, red).
fn counts(out: &Output) -> (u64, u64, u64, u64, u64) {
    let line = closing(out);
    let numbers: Vec<u64> = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|word| !word.is_empty())
        .map(|word| word.parse().expect("a count"))
        .collect();
    let [steps, cases, mutants, answered, red] = numbers[..] else {
        panic!("five counts: {line}");
    };
    (steps, cases, mutants, answered, red)
}

fn git_dir(dir: &Path) -> PathBuf {
    PathBuf::from(common::git_in(dir, &["rev-parse", "--absolute-git-dir"]).trim())
}

/// The lap record of `main`.
fn record(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(git_dir(dir).join("batten-receipts").join("lap.main"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn head(dir: &Path) -> String {
    common::git_in(dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

fn green(out: &Output) {
    assert_eq!(out.status.code(), Some(0), "{}{}", stdout(out), stderr(out));
}

/// Fails by: a cold lap that skips a unit or answers one, a second lap that
/// re-runs the census, or a store deleted between laps that still answers.
#[test]
fn a_cold_lap_stores_a_result_for_every_unit() {
    let dir = fixture("cold", &rows(), "");
    let first = lap(&dir);
    green(&first);
    assert_eq!(closing(&first), COLD, "{}", stderr(&first));
    let second = lap(&dir);
    green(&second);
    let (steps, _, _, answered, _) = counts(&second);
    assert!(steps == CEILING_B, "{}", closing(&second));
    assert!(steps < 4 && answered > 0, "{}", closing(&second));
    // THE MIRROR: with the lap's stores gone, nothing is answered.
    for store in ["batten-receipts", "batten-keyed"] {
        let _ = std::fs::remove_dir_all(git_dir(&dir).join(store));
    }
    let third = lap(&dir);
    green(&third);
    assert_eq!(closing(&third), COLD, "{}", stderr(&third));
}

/// Fails by: the same commit again running any step (N1: the receipt early
/// return is off, so the gate runs and answers from step receipts).
#[test]
fn the_same_commit_again_stays_within_its_ceiling() {
    let dir = fixture("same", &rows(), "");
    green(&lap(&dir));
    let again = lap(&dir);
    green(&again);
    let (steps, _, _, answered, red) = counts(&again);
    assert!(steps == CEILING_B, "{}", closing(&again));
    assert_eq!((answered, red), (4, 0), "{}", closing(&again));
}

/// Fails by: a `//` edit re-running more steps than its ceiling, or none.
#[test]
fn a_comment_edit_stays_within_its_ceiling() {
    let dir = fixture("comment", &rows(), "");
    green(&lap(&dir));
    edit(&dir, "src/lib.rs", "pub fn f2", "// a note\npub fn f2");
    let out = lap(&dir);
    green(&out);
    let (steps, cases, mutants, _, _) = counts(&out);
    assert!(steps <= CEILING_C, "{}", closing(&out));
    assert!(steps > 0, "a re-keyed row ran: {}", closing(&out));
    assert_eq!((cases, mutants), (0, 0), "{}", closing(&out));
}

/// Fails by: a function edit that re-runs a row that does not read `src`, or
/// skips one that does.
#[test]
fn a_function_edit_stays_within_its_ceiling() {
    let dir = fixture("function", &rows(), "");
    green(&lap(&dir));
    edit(&dir, "src/lib.rs", "    1\n", "    1 + 0\n");
    let out = lap(&dir);
    green(&out);
    let (steps, _, _, answered, _) = counts(&out);
    assert_eq!((steps, answered), (3, 1), "{}", closing(&out));
}

/// Fails by: a `[[rule]]` field edit re-running more than `fmt`.
#[test]
fn a_config_table_edit_stays_within_its_ceiling() {
    let dir = fixture("config", &rows(), "");
    green(&lap(&dir));
    edit(
        &dir,
        "batten.toml",
        "severity = \"warn\"",
        "severity = \"deny\"",
    );
    let out = lap(&dir);
    green(&out);
    let (steps, _, _, _, _) = counts(&out);
    assert!(steps <= CEILING_E, "{}", closing(&out));
}

/// Fails by: the pin flip re-running more than `CEILING_P` (Q3; CLOUD-2983
/// tightens it to the exact p line).
#[test]
fn the_pin_flip_stays_within_its_ceiling() {
    let dir = fixture("pin", &rows(), "engine = { release = \"v0.0.1\" }\n");
    green(&lap(&dir));
    edit(&dir, "batten.toml", "v0.0.1", "v0.0.2");
    let out = lap(&dir);
    green(&out);
    let (steps, _, _, _, _) = counts(&out);
    assert!(steps == CEILING_P, "{}", closing(&out));
}

/// Fails by: a path that returns without the closing line.
#[test]
fn the_closing_line_prints_on_every_exit_path() {
    let dir = fixture("paths", &rows(), "");
    // USAGE: no gate named, so nothing ran.
    let usage = verify(&dir, None);
    assert_eq!(usage.status.code(), Some(1), "{}", stderr(&usage));
    assert_eq!(closing(&usage), NOTHING);
    // CLEAN.
    let clean = lap(&dir);
    green(&clean);
    assert_eq!(closing(&clean), COLD);
    // REFUSED: a gate that exits 1 is a refused verify.
    let red = verify(&dir, Some("false"));
    assert_eq!(red.status.code(), Some(2), "{}", stderr(&red));
    assert!(closing(&red).starts_with("lap ran "), "{}", stdout(&red));
}

/// Fails by: a breach recorded clean, a breach read as a refused verify, or a
/// ceiling at its count that breaches (Q2).
#[test]
fn a_count_over_its_ceiling_is_red() {
    const MESSAGE: &str =
        "::error:: land: lap ceiling c exceeded: ran 2 step(s) against a ceiling of 1";
    for (limit, breached) in [(1, true), (2, false)] {
        let dir = fixture(
            &format!("breach-{limit}"),
            &breach_rows(),
            &format!("\n[lap_ceiling.c]\nsteps = {limit}\n"),
        );
        green(&lap(&dir));
        edit(&dir, "src/lib.rs", "pub fn f2", "// a note\npub fn f2");
        let sha = head(&dir);
        let out = lap(&dir);
        let (said, text, lines) = (stderr(&out), stdout(&out), record(&dir));
        if breached {
            assert_eq!(out.status.code(), Some(2), "{text}{said}");
            assert!(said.contains(MESSAGE), "{said}");
            let at = lines
                .iter()
                .position(|line| line == &format!("verify refused {sha} -"))
                .unwrap_or_else(|| panic!("no refused line: {lines:?}"));
            assert_eq!(
                lines.get(at + 1).map(String::as_str),
                Some("lap ceiling c step 2 1"),
                "{lines:?}"
            );
            assert!(
                !lines.contains(&format!("verify clean {sha} -")),
                "{lines:?}"
            );
            assert!(!text.contains("passed the configured gate"), "{text}");
            assert!(!said.contains("check run red"), "{said}");
        } else {
            assert_eq!(out.status.code(), Some(0), "{text}{said}");
            assert!(!said.contains("lap ceiling"), "{said}");
            assert!(
                lines.contains(&format!("verify clean {sha} -")),
                "{lines:?}"
            );
            assert!(
                !lines.iter().any(|line| line.starts_with("lap ceiling")),
                "{lines:?}"
            );
        }
    }
}
