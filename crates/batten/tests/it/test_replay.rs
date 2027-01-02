//! The base-test replay (CLOUD-2090): each modified `#[test]`'s BASE body is run
//! against HEAD's code, and a base expectation HEAD no longer meets is refused by
//! name unless a recorded answer admits it.
//!
//! The subject is a tiny cargo crate in a scratch repository, so each case
//! compiles a handful of lines. Its `Cargo.toml` declares its own `[workspace]`
//! because the materialised tree lands under a state directory inside this
//! repository's `target/`, where cargo would otherwise adopt the enclosing
//! workspace.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{self, StateHome as _};

use std::path::{Path, PathBuf};
use std::process::Output;

const MANIFEST: &str = "\
[package]
name = \"replayed\"
version = \"0.1.0\"
edition = \"2021\"

[workspace]
";

const BASE: &str = "\
pub fn add(a: u32, b: u32) -> u32 {
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn sums() {
        assert_eq!(super::add(2, 2), 4);
    }
}
";

/// A repository whose first commit carries the crate at `BASE`, and the sha.
fn repo(name: &str) -> (PathBuf, String) {
    let dir = common::scratch(name);
    common::write(&dir, "Cargo.toml", MANIFEST);
    common::write(&dir, "src/lib.rs", BASE);
    common::write(&dir, ".gitignore", "target/\nCargo.lock\n");
    common::init_repo(&dir);
    crate::common::commit_all(&dir, "base");
    let base = crate::common::head(&dir);
    (dir, base)
}

/// Commit `lib` as HEAD.
fn head(dir: &Path, lib: &str) {
    common::write(dir, "src/lib.rs", lib);
    crate::common::commit_all(dir, "head");
}

fn data_dir(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap().to_os_string();
    name.push(".data");
    dir.with_file_name(name)
}

/// Run the replay. The outer run's `NEXTEST_PROFILE` is removed: a caller's
/// may name a profile this scratch crate does not declare (this repository's
/// CI named `ci` until CLOUD-2588), and nextest would refuse the replay before
/// running it. In a real repository the tree carries its own
/// profiles, which is why the verb passes the variable through and this does not.
fn replay(dir: &Path, base: &str) -> Output {
    common::batten()
        .state_dir(&data_dir(dir))
        .env_remove("NEXTEST_PROFILE")
        .args(["test", "replay", "--base", base])
        .current_dir(dir)
        .streamed_output()
        .expect("run batten")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn no_modified_test_builds_nothing() {
    let (dir, base) = repo("replay-none");
    head(
        &dir,
        &BASE.replace(
            "mod tests {\n",
            "mod tests {\n    #[test]\n    fn added() {\n        assert!(true);\n    }\n",
        ),
    );
    let output = replay(&dir, &base);
    assert!(output.status.success(), "{}", text(&output));
    assert!(output.stdout.is_empty(), "an added test is never replayed");
    // NOTHING BUT THE FACT CACHE (CLOUD-2904): the replay keeps the merge base
    // it computed (`961faf3e3`), which is neither a tree nor a build; anything
    // else under the repository's data directory is one of those.
    let kept: Vec<String> = std::fs::read_dir(data_dir(&dir).join("batten"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|repo| {
            std::fs::read_dir(repo.path())
                .into_iter()
                .flatten()
                .flatten()
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "cache")
        .collect();
    assert_eq!(
        kept,
        Vec::<String>::new(),
        "nothing modified, so no tree is materialised and nothing is built"
    );
}

#[test]
fn a_rewritten_body_whose_base_still_passes_is_clean() {
    let (dir, base) = repo("replay-clean");
    head(
        &dir,
        &BASE.replace(
            "assert_eq!(super::add(2, 2), 4);",
            "let four = super::add(2, 2);\n        assert_eq!(four, 4);",
        ),
    );
    let output = replay(&dir, &base);
    assert!(output.status.success(), "{}", text(&output));
    assert!(output.stdout.is_empty(), "{}", text(&output));
}

/// HEAD breaks `add` for this input and loosens the test to match: the base
/// expectation no longer holds, and the replay names it.
fn narrowed(dir: &Path) {
    head(
        dir,
        &BASE
            .replace("    a + b\n", "    if a == 2 { 5 } else { a + b }\n")
            .replace(
                "assert_eq!(super::add(2, 2), 4);",
                "assert!(super::add(2, 2) > 3);",
            ),
    );
}

#[test]
fn a_narrowed_expectation_is_refused_by_name() {
    let (dir, base) = repo("replay-narrowed");
    narrowed(&dir);
    let output = replay(&dir, &base);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("test-expectation-changed src/lib.rs::tests::sums (refused not-asked)"),
        "{}",
        text(&output)
    );
}

/// A REFUSAL NAMES ITS CAUSE (CLOUD-2505). The pair was asked, and the answer
/// chosen does not say `Admit`, so the line says that rather than reading as
/// never asked.
#[test]
fn an_answer_that_does_not_admit_names_its_cause() {
    let (dir, base) = repo("replay-not-admitted");
    narrowed(&dir);
    let pair = "test-expectation-changed src/lib.rs::tests::sums";
    let entry = batten_facts::json::json!({
        "question": format!("Override `{pair}`?"),
        "options": [
            {"label": "Yes, override", "description": "the expectation changes"},
            {"label": "No", "description": "keep it"}
        ],
        "answer": "Yes, override",
        "at": 1
    });
    common::write(&dir, ".batten/asked.jsonl", &format!("{entry}\n"));
    let output = replay(&dir, &base);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains(&format!("{pair} (refused answered-without-admit)")),
        "{}",
        text(&output)
    );
}

#[test]
fn an_asked_admission_lets_it_land() {
    let (dir, base) = repo("replay-admitted");
    narrowed(&dir);
    let pair = "test-expectation-changed src/lib.rs::tests::sums";
    let entry = batten_facts::json::json!({
        "question": format!("Admit `{pair}`? add(2, 2) is 5 now, by design."),
        "options": [
            {"label": "Admit", "description": "the expectation changes"},
            {"label": "Refuse", "description": "keep it"}
        ],
        "answer": "Admit",
        "at": 1
    });
    common::write(&dir, ".batten/asked.jsonl", &format!("{entry}\n"));
    let output = replay(&dir, &base);
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("(asked)"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_removed_test_is_refused_by_name() {
    let (dir, base) = repo("replay-removed");
    head(
        &dir,
        &BASE.replace(
            "    #[test]\n    fn sums() {\n        assert_eq!(super::add(2, 2), 4);\n    }\n",
            "",
        ),
    );
    let output = replay(&dir, &base);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("test-removed src/lib.rs::tests::sums (refused not-asked)"),
        "{}",
        text(&output)
    );
}

/// Whether `root` holds a directory named `name` at any depth.
fn holds_directory_named(root: &Path, name: &str) -> bool {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let path = entry.path();
            path.is_dir() && (entry.file_name() == name || holds_directory_named(&path, name))
        })
}

/// The replay's build lives under the checkout's `target/`, where the prune
/// derives it as a nested build tree, and never in the state directory, where
/// no reclaim reaches it (CLOUD-2196: 5308 MB there on #1132).
#[test]
fn a_replay_builds_where_the_prune_can_reach_it() {
    let (dir, base) = repo("replay-placed");
    head(
        &dir,
        &BASE.replace(
            "assert_eq!(super::add(2, 2), 4);",
            "let four = super::add(2, 2);\n        assert_eq!(four, 4);",
        ),
    );
    let output = replay(&dir, &base);
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        dir.join("target").join("replay").join("debug").is_dir(),
        "the replay builds under the checkout's target/"
    );
    assert!(
        // `debug`, not `target`: the throwaway tree carries nextest's own run
        // store at `tree/target/nextest`, which is no build and goes with it.
        !holds_directory_named(&data_dir(&dir), "debug"),
        "no build tree is left under the state directory"
    );
}

/// CRASH-ONLY: each verdict is journaled the moment it is read, so a rerun over
/// the same HEAD and base reads every one back and builds nothing. The build
/// tree is removed between the runs; a rerun that judged anything would
/// rebuild it, and one that read nothing back would not name the test again.
#[test]
fn a_rerun_over_the_same_head_and_base_reads_every_verdict_back() {
    let (dir, base) = repo("replay-journaled");
    narrowed(&dir);
    let first = replay(&dir, &base);
    assert_eq!(first.status.code(), Some(2), "{}", text(&first));
    let built = dir.join("target").join("replay");
    assert!(built.is_dir(), "the first run builds: {}", text(&first));
    std::fs::remove_dir_all(&built).unwrap();
    let second = replay(&dir, &base);
    assert_eq!(second.status.code(), Some(2), "{}", text(&second));
    assert_eq!(
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&first.stdout),
        "the journaled verdict reads as the judged one"
    );
    assert!(
        !built.exists(),
        "every verdict was journaled, so nothing was built"
    );
}

/// The spliced files a union run is asked over, by path.
type Splices = std::collections::BTreeMap<String, (String, Vec<batten::replay::Modified>)>;

/// How a body fares in a union run: compiled and passed, compiled and
/// failed, or refused by the compiler.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fares {
    Passes,
    Fails,
    DoesNotCompile,
}

/// A union run over `splices` as `cargo nextest` answers it, each body judged
/// by `fares` over the spliced file's HEAD text: what a real build of this
/// fixture gives, handed to the replay as data. With `control`, the HEAD
/// bodies run, as the replay's control does; otherwise the spliced base ones.
fn nextest_over(
    splices: &Splices,
    control: bool,
    fares: &dyn Fn(&str, &str) -> Fares,
) -> (i32, String) {
    use std::fmt::Write as _;
    let mut lines = String::new();
    let mut refused = String::new();
    let mut failed = false;
    for (path, (head_text, modified)) in splices {
        let spans = batten::replay::spliced_lines(head_text, modified);
        for test in modified {
            let body = if control {
                &head_text[test.head_body.0..test.head_body.1]
            } else {
                test.base_body.as_str()
            };
            match fares(head_text, body) {
                Fares::Passes => {
                    let _ = writeln!(lines, "        PASS [   0.001s] fix {}", test.inner);
                }
                Fares::Fails => {
                    failed = true;
                    let _ = writeln!(lines, "        FAIL [   0.001s] fix {}", test.inner);
                }
                Fares::DoesNotCompile => {
                    let line = spans
                        .iter()
                        .find(|(inner, _, _)| *inner == test.inner)
                        .map_or(1, |(_, first, _)| *first);
                    let _ = writeln!(
                        refused,
                        "error[E0425]: cannot find function\n  --> {path}:{line}:9"
                    );
                }
            }
        }
    }
    if !refused.is_empty() {
        return (101, format!("{refused}error: could not compile `fix`\n"));
    }
    (if failed { 100 } else { 0 }, lines)
}

/// `test replay --base base` over `dir`, in-process, each union run answered
/// by [`nextest_over`] under `fares`: the exit and what it printed.
fn replayed(
    dir: &Path,
    base: &str,
    structural: bool,
    fares: &dyn Fn(&str, &str) -> Fares,
) -> (batten::ExitCode, String) {
    let _ = common::scratch_state_root();
    let union = |splices: &Splices| Some(nextest_over(splices, false, fares));
    let control = |splices: &Splices| Some(nextest_over(splices, true, fares));
    let mut out = Vec::new();
    let code = batten::replay::run_with(
        &batten::run_cache::ParseCache::off(),
        dir,
        base.trim(),
        (false, structural),
        (&union, &control),
        &mut out,
    )
    .expect("the replay decides");
    (code, String::from_utf8(out).expect("UTF-8"))
}

/// How [`BASE`]'s `sums` fares over a HEAD `lib.rs`: `add(2, 2)` is 5 where
/// HEAD narrowed it, and a body naming `add` does not compile where HEAD
/// renamed it.
fn sums_fares(head: &str, body: &str) -> Fares {
    let add_is = if head.contains("if a == 2 { 5 }") {
        5
    } else {
        4
    };
    if body.contains("super::add(") && !head.contains("pub fn add(") {
        return Fares::DoesNotCompile;
    }
    let holds = if body.contains("assert_eq!(super::add(2, 2), 4)") {
        add_is == 4
    } else {
        true
    };
    if holds { Fares::Passes } else { Fares::Fails }
}

/// The kept tree is HEAD's: a HEAD that moves rematerialises it, and the test
/// whose base body is unchanged but whose HEAD moved is judged again, here to
/// a different verdict.
#[test]
fn a_moved_head_judges_again() {
    let (dir, base) = repo("replay-moved-head");
    narrowed(&dir);
    let (code, said) = replayed(&dir, &base, false, &sums_fares);
    assert_eq!(code, batten::ExitCode::Violation, "{said}");
    head(
        &dir,
        &BASE.replace(
            "assert_eq!(super::add(2, 2), 4);",
            "assert!(super::add(2, 2) > 3);",
        ),
    );
    let (code, said) = replayed(&dir, &base, false, &sums_fares);
    assert_eq!(code, batten::ExitCode::Success, "{said}");
    assert!(said.is_empty(), "{said}");
}

/// A BODY THAT DID NOT COMPILE KEEPS THAT NAME ON A RERUN. Read back from the
/// journal it was reported as a changed expectation, so the finding's id, and
/// with it the admission that answers it, turned on whether the run was warm.
///
/// Fails by: the two runs naming the body under different ids.
#[test]
fn a_body_that_did_not_compile_reads_back_as_itself() {
    let (dir, base) = repo("replay-uncompiled-twice");
    head(
        &dir,
        &BASE.replace("pub fn add(", "pub fn plus(").replace(
            "super::add(2, 2), 4);",
            "super::plus(2, 2), 4);\n        let _ = 0;",
        ),
    );
    let found = |said: &str| -> Vec<String> {
        said.lines()
            .filter(|line| line.contains("src/lib.rs"))
            .map(str::to_owned)
            .collect()
    };
    let (_, cold) = replayed(&dir, &base, false, &sums_fares);
    assert!(cold.contains("test-body-uncompiled"), "premise: {cold}");
    let (_, warm) = replayed(&dir, &base, false, &|_, _| {
        unreachable!("every verdict was journaled")
    });
    assert_eq!(found(&warm), found(&cold), "{warm}");
    assert!(!warm.contains("test-expectation-changed"), "{warm}");
}

/// A FAILED UNION BUILD NAMES WHERE ITS COMPILER OUTPUT IS KEPT (#1276), in
/// the plain report: HEAD drops the function the base body calls. It says each
/// non-compiling body is its own finding, never that the union failed: that
/// wording sent two sessions to rebuild a charging loop that already shipped
/// (CLOUD-3014).
#[test]
fn a_union_build_that_failed_names_its_kept_output() {
    let (dir, base) = repo("replay-kept-log");
    head(
        &dir,
        &BASE.replace("pub fn add(", "pub fn plus(").replace(
            "super::add(2, 2), 4);",
            "super::plus(2, 2), 4);\n        let _ = 0;",
        ),
    );
    let output = replay(&dir, &base);
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("test replay: some base bodies did not compile against HEAD"),
        "{}",
        text(&output)
    );
}

/// A `--structural` run builds nothing, so it names no log an earlier run kept.
///
/// Fails by: a kept log's pointer printed on a structural run.
#[test]
fn a_structural_run_names_no_kept_log() {
    let (built, base) = repo("replay-structural-build-log");
    head(
        &built,
        &BASE.replace("pub fn add(", "pub fn plus(").replace(
            "super::add(2, 2), 4);",
            "super::plus(2, 2), 4);\n        let _ = 0;",
        ),
    );
    let (ran, ran_base) = repo("replay-structural-run-log");
    narrowed(&ran);
    for (dir, base, log) in [
        (&built, &base, "did not compile against HEAD"),
        (&ran, &ran_base, "a union test run failed"),
    ] {
        let (_, full) = replayed(dir, base, false, &sums_fares);
        assert!(full.contains(log), "premise: {full}");
        let (_, after) = replayed(dir, base, true, &sums_fares);
        assert!(!after.contains(log), "{after}");
    }
}

/// A crate whose test names an item through a path, for the item-move cases
/// (CLOUD-2790): `value` lives in `a`, the test spells `crate::a::value`.
const ITEMS_LIB: &str = "\
pub mod a;
pub mod b;

#[cfg(test)]
mod tests {
    #[test]
    fn named() {
        assert_eq!(crate::a::value(), 1);
    }
}
";

fn items_repo(name: &str) -> (PathBuf, String) {
    let dir = common::scratch(name);
    common::write(&dir, "Cargo.toml", MANIFEST);
    common::write(&dir, "src/lib.rs", ITEMS_LIB);
    common::write(&dir, "src/a.rs", "pub fn value() -> u8 {\n    1\n}\n");
    common::write(&dir, "src/b.rs", "");
    common::write(&dir, ".gitignore", "target/\nCargo.lock\n");
    common::init_repo(&dir);
    crate::common::commit_all(&dir, "base");
    let base = crate::common::head(&dir);
    (dir, base)
}

/// `value` moves to `b`, returning `returns`, and the test's assertion becomes
/// `body`.
fn moved_to_b(dir: &Path, body: &str, returns: &str) {
    common::write(dir, "src/a.rs", "");
    common::write(
        dir,
        "src/b.rs",
        &format!("pub fn value() -> u8 {{\n    {returns}\n}}\n"),
    );
    common::write(
        dir,
        "src/lib.rs",
        &ITEMS_LIB.replace("assert_eq!(crate::a::value(), 1);", body),
    );
    crate::common::commit_all(dir, "head");
}

/// Fails by: a path respelled at a moved item's new home read as a modified
/// assertion — the admission every respelled test used to cost. The crate sits
/// at the repository's root, so this also shows the index reads the tree's own
/// manifest rather than this repository's `crates/` layout.
#[test]
fn a_test_respelled_at_a_moved_items_home_is_clean() {
    let (dir, base) = items_repo("replay-item-moved");
    moved_to_b(&dir, "assert_eq!(crate::b::value(), 1);", "1");
    let output = replay(&dir, &base);
    assert!(output.status.success(), "{}", text(&output));
    assert!(output.stdout.is_empty(), "{}", text(&output));
}

/// Fails by: an unrelated item that merely shares the deleted one's name read
/// as its move, so a test switched to it passed unjudged.
#[test]
fn a_test_switched_to_another_item_of_its_name_is_reported() {
    let (dir, base) = items_repo("replay-item-switched");
    moved_to_b(&dir, "assert_eq!(crate::b::value(), 2);", "2");
    let output = replay(&dir, &base);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("test-expectation-changed src/lib.rs::tests::named"),
        "{}",
        text(&output)
    );
}

/// A two-crate workspace for the cross-crate move (CLOUD-2804): `one` and `two`,
/// each with a `testing` module, and `one`'s holding a test over its helper.
fn two_crates(name: &str) -> (PathBuf, String) {
    let dir = common::scratch(name);
    common::write(
        &dir,
        "Cargo.toml",
        "[workspace]\nmembers = [\"one\", \"two\"]\nresolver = \"2\"\n",
    );
    for krate in ["one", "two"] {
        common::write(
            &dir,
            &format!("{krate}/Cargo.toml"),
            &format!("[package]\nname = \"{krate}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        );
        common::write(&dir, &format!("{krate}/src/lib.rs"), "pub mod testing;\n");
    }
    common::write(
        &dir,
        "one/src/testing.rs",
        &format!("pub fn kept() {{}}\n{MOVED}"),
    );
    common::write(&dir, "two/src/testing.rs", "pub fn other() {}\n");
    common::write(&dir, ".gitignore", "target/\nCargo.lock\n");
    common::init_repo(&dir);
    crate::common::commit_all(&dir, "base");
    let base = crate::common::head(&dir);
    (dir, base)
}

/// The helper and its test, moved together between the crates.
const MOVED: &str = "\
pub fn helper() -> u8 {
    1
}

#[cfg(test)]
mod tests {
    #[test]
    fn moved_across() {
        assert_eq!(crate::testing::helper(), 1);
    }
}
";

/// Fails by: a test whose name and body reappear in another crate read as
/// removed, because its old file still exists (no file-level move pairs it) and
/// the item index never saw a `cfg(test)` item. Measured on #1276: the
/// `batten-core` cut moved `testing.rs`' test and the structural replay refused it.
#[test]
fn a_test_moved_to_another_crate_is_not_removed() {
    let (dir, base) = two_crates("replay-cross-crate");
    common::write(&dir, "one/src/testing.rs", "pub fn kept() {}\n");
    common::write(
        &dir,
        "two/src/testing.rs",
        &format!("pub fn other() {{}}\n{MOVED}"),
    );
    crate::common::commit_all(&dir, "head");
    let output = common::batten()
        .state_dir(&data_dir(&dir))
        .args(["test", "replay", "--structural", "--base", base.trim()])
        .current_dir(&dir)
        .streamed_output()
        .expect("run batten");
    assert!(output.status.success(), "{}", text(&output));
    assert!(output.stdout.is_empty(), "{}", text(&output));
    // Anti-vacuity: the same test deleted outright is still refused.
    common::write(&dir, "two/src/testing.rs", "pub fn other() {}\n");
    crate::common::commit_all(&dir, "gone");
    let output = common::batten()
        .state_dir(&data_dir(&dir))
        .args(["test", "replay", "--structural", "--base", base.trim()])
        .current_dir(&dir)
        .streamed_output()
        .expect("run batten");
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("test-removed one/src/testing.rs::tests::moved_across"),
        "{}",
        text(&output)
    );
}

/// A file `git.rs` with a helper whose name another file shares (so no
/// tree-wide unique name pairs it), its own test, and a test left behind in
/// `other.rs` naming it through `crate::`.
fn git_rs(returns: &str, moved_expects: &str) -> String {
    format!(
        "pub fn run() -> u8 {{\n    {returns}\n}}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn moved() {{\n        assert_eq!(crate::git::run(), {moved_expects});\n    }}\n}}\n"
    )
}

fn other_rs(call: &str, expects: &str) -> String {
    format!(
        "pub fn run() -> u8 {{\n    9\n}}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn uses() {{\n        let got = {call};\n        assert_eq!(got, {expects});\n    }}\n}}\n"
    )
}

/// `one` holding `git` and `other`, committed as base.
fn uncut(name: &str) -> (PathBuf, String) {
    let dir = common::scratch(name);
    common::write(
        &dir,
        "Cargo.toml",
        "[workspace]\nmembers = [\"one\"]\nresolver = \"2\"\n",
    );
    common::write(
        &dir,
        "one/Cargo.toml",
        "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    common::write(&dir, "one/src/lib.rs", "pub mod git;\npub mod other;\n");
    common::write(&dir, "one/src/git.rs", &git_rs("1", "1"));
    common::write(
        &dir,
        "one/src/other.rs",
        &other_rs("crate::git::run()", "1"),
    );
    common::write(&dir, ".gitignore", "target/\nCargo.lock\n");
    common::init_repo(&dir);
    crate::common::commit_all(&dir, "base");
    let base = crate::common::head(&dir);
    (dir, base)
}

/// `git` cut out of `one` into `two` as `cut-crate` cuts it: the file moved
/// verbatim, and `other.rs`' path to it respelled `two::git`.
fn cut(dir: &Path, git: &str, other: &str) {
    common::write(
        dir,
        "Cargo.toml",
        "[workspace]\nmembers = [\"one\", \"two\"]\nresolver = \"2\"\n",
    );
    common::write(
        dir,
        "one/Cargo.toml",
        "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ntwo = { path = \"../two\" }\n",
    );
    common::write(
        dir,
        "two/Cargo.toml",
        "[package]\nname = \"two\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    common::write(dir, "one/src/lib.rs", "pub mod other;\n");
    std::fs::remove_file(dir.join("one/src/git.rs")).unwrap();
    common::write(dir, "two/src/lib.rs", "pub mod git;\n");
    common::write(dir, "two/src/git.rs", git);
    common::write(dir, "one/src/other.rs", other);
    crate::common::commit_all(dir, "cut");
}

/// Fails by: a test the cut moved reads as modified, since `run` is declared
/// in two files and no tree-wide pairing follows it, and a left-behind test
/// whose base body says `crate::git` is spliced unrespelled, so it does not
/// compile at HEAD and is refused as an expectation change. Measured on #1276:
/// 750 such refusals at c4426587.
#[test]
fn a_test_moved_by_a_crate_cut_replays_clean() {
    let (dir, base) = uncut("replay-cut-clean");
    // `uses` is rewritten beyond the respelling, so its base body is spliced
    // and run: it must be spliced in the cut's spelling to compile.
    cut(
        &dir,
        &git_rs("1", "1"),
        &other_rs("two::git::run() + 0", "1"),
    );
    let output = replay(&dir, base.trim());
    assert!(output.status.success(), "{}", text(&output));
    assert!(output.stdout.is_empty(), "{}", text(&output));
}

/// Anti-vacuity for the test above: the same cut with each assertion changed
/// is still refused, by name, for both the moved test and the left-behind one.
#[test]
fn a_test_moved_by_a_crate_cut_with_a_changed_assertion_is_refused() {
    let (dir, base) = uncut("replay-cut-changed");
    cut(&dir, &git_rs("2", "2"), &other_rs("two::git::run()", "2"));
    // HEAD's `two::git::run` returns 2: a body holds where it expects 2.
    let cut_fares = |_: &str, body: &str| {
        if body.contains(", 2);") {
            Fares::Passes
        } else {
            Fares::Fails
        }
    };
    let (code, said) = replayed(&dir, &base, false, &cut_fares);
    assert_eq!(code, batten::ExitCode::Violation, "{said}");
    for test in [
        "two/src/git.rs::tests::moved",
        "one/src/other.rs::tests::uses",
    ] {
        assert!(
            said.contains(&format!("test-expectation-changed {test}")),
            "{said}"
        );
    }
}

/// A repository whose first commit holds `lib.rs` with one test, `checked`,
/// making two assertions.
fn a_checked_test(name: &str) -> (PathBuf, String) {
    let dir = common::scratch(name);
    common::write(&dir, "Cargo.toml", MANIFEST);
    common::write(
        &dir,
        "src/lib.rs",
        "pub fn two() -> u32 {\n    2\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn checked() {\n        assert_eq!(super::two(), 2);\n        assert!(super::two() > 1);\n    }\n}\n",
    );
    common::init_repo(&dir);
    crate::common::commit_all(&dir, "base");
    let base = crate::common::head(&dir);
    (dir, base)
}

/// Commit `checked` moved out of `lib.rs` into `cases.rs` with `body`.
fn moved_with(dir: &Path, body: &str) {
    common::write(
        dir,
        "src/lib.rs",
        "pub fn two() -> u32 {\n    2\n}\n\n#[cfg(test)]\nmod cases;\n",
    );
    common::write(
        dir,
        "src/cases.rs",
        &format!("#[test]\nfn checked() {{\n{body}}}\n"),
    );
    crate::common::commit_all(dir, "moved");
}

/// Fails by: a test moved to another file with one of its assertions traded
/// for an `.unwrap()` read as a move, so the structural replay lets a weaker
/// test stand in for the one it replaced (CLOUD-2904). The anti-vacuity arm: the
/// same move keeping both assertions is clean.
#[test]
fn a_moved_test_that_trades_an_assertion_for_an_unwrap_is_refused() {
    let no_fares = |_: &str, _: &str| -> Fares { unreachable!("a structural run builds nothing") };

    let (kept, kept_base) = a_checked_test("replay-moved-kept");
    moved_with(
        &kept,
        "    assert_eq!(crate::two(), 2);\n    assert!(crate::two() > 1);\n",
    );
    let (code, printed) = replayed(&kept, &kept_base, true, &no_fares);
    assert_eq!(
        code,
        batten::ExitCode::Success,
        "a faithful move is clean: {printed}"
    );

    let (traded, traded_base) = a_checked_test("replay-moved-traded");
    moved_with(
        &traded,
        "    assert_eq!(crate::two(), 2);\n    Some(crate::two()).filter(|n| *n > 1).unwrap();\n",
    );
    let (code, printed) = replayed(&traded, &traded_base, true, &no_fares);
    assert_ne!(code, batten::ExitCode::Success, "{printed}");
    assert!(
        printed.contains("test-removed src/lib.rs::tests::checked"),
        "the traded move is refused by name: {printed}"
    );
}
