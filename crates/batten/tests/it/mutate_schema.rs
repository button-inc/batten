//! The schema sweep end to end, over a crate small enough to build in seconds:
//! one build with every mutant switched in, the unviable loop, the reach run,
//! each verdict judged by switch, and a second sweep reusing the first's.

use crate::common;
use std::path::Path;

/// The fixture crate's library. Each function is the site of one verdict.
const LIB: &str = "pub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n\
pub fn same(a: u8, b: u8) -> bool {\n    a == b\n}\n\
pub fn untested() -> bool {\n    true\n}\n\
pub const fn two() -> u8 {\n    2\n}\n\
pub const TWO: u8 = two();\n\
pub const fn three() -> u8 {\n    3\n}\n\
pub fn five() -> u8 {\n    5\n}\n\
#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), super::five());\n    }\n\
    #[test]\n    fn compares() {\n        assert!(super::same(1, 1));\n    }\n\
    #[test]\n    fn triples() {\n        assert_eq!(super::three(), 3);\n    }\n}\n";

/// One mutant as `cargo mutants --list --json` prints it.
fn mutant(
    name: &str,
    genre: &str,
    replacement: &str,
    span: [usize; 4],
    function: (&str, &str, [usize; 4]),
) -> batten_facts::json::Value {
    let at = |s: [usize; 4]| {
        batten_facts::json::json!({
            "start": {"line": s[0], "column": s[1]},
            "end": {"line": s[2], "column": s[3]},
        })
    };
    batten_facts::json::json!({
        "name": name,
        "file": "src/lib.rs",
        "package": "fix",
        "genre": genre,
        "replacement": replacement,
        "span": at(span),
        "function": {
            "function_name": function.0,
            "return_type": function.1,
            "span": at(function.2),
        },
    })
}

/// A committed fixture crate whose library is [`LIB`], with a nextest profile
/// that ends a hang in seconds.
pub(crate) fn seeded(name: &str) -> std::path::PathBuf {
    seeded_with(name, LIB)
}

/// [`seeded`] over the library `lib`.
fn seeded_with(name: &str, lib: &str) -> std::path::PathBuf {
    let repo = common::scratch_repo(name);
    common::write(
        &repo,
        "Cargo.toml",
        "[package]\nname = \"fix\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [workspace]\n",
    );
    common::write(
        &repo,
        ".config/nextest.toml",
        // A 600 MS CUT (CLOUD-2904): the hang is caught when the control
        // passes inside a fifth of it, and the fixture's control is one
        // function's test, inside 120 ms; the hang's busy loop ran out the
        // whole cut on every sweep that judged it, 99% of a case's samples at
        // the two-second cut.
        "[profile.mutants]\nfail-fast = true\n\
         slow-timeout = { period = \"300ms\", terminate-after = 2 }\n",
    );
    common::write(&repo, "src/lib.rs", lib);
    crate::common::commit_all(&repo, "seed");
    repo
}

/// The listing every verdict comes from, written under the case's own scratch
/// `name` where the sweep reads it.
pub(crate) fn listing(name: &str) -> String {
    let add = ("add", "-> u8", [1, 1, 3, 2]);
    let untested = ("untested", "-> bool", [7, 1, 9, 2]);
    let listing = batten_facts::json::json!([
        mutant("kill", "BinaryOperator", "*", [2, 7, 2, 8], add),
        mutant(
            "survive",
            "BinaryOperator",
            "<=",
            [5, 7, 5, 9],
            ("same", "-> bool", [4, 1, 6, 2]),
        ),
        mutant("unreached", "FnValue", "false", [8, 5, 8, 9], untested),
        mutant("ill-typed", "FnValue", "\"x\"", [2, 5, 2, 10], add),
        mutant("hang", "FnValue", "loop {}", [2, 5, 2, 10], add),
        mutant(
            "const-caller",
            "FnValue",
            "0",
            [11, 5, 11, 6],
            ("two", "-> u8", [10, 1, 12, 2]),
        ),
        mutant(
            "const-kill",
            "FnValue",
            "0",
            [15, 5, 15, 6],
            ("three", "-> u8", [14, 1, 16, 2]),
        ),
        mutant("field", "StructField", "", [8, 5, 8, 9], untested),
    ]);
    let file = common::scratch(name).join("listing.json");
    std::fs::write(&file, listing.to_string()).unwrap();
    file.to_string_lossy().into_owned()
}

/// Whether reach runs cases under a tracer on this host ([`common::traced`]).
fn traced() -> bool {
    common::traced()
}

/// The verdict counts every sweep of the fixture reaches. The hang is CAUGHT,
/// not a timeout (CLOUD-2904's hang-as-caught): its case is cut at its own
/// limit while its control passes inside a fifth of it, so the mutant's run is
/// what ran long, and a run that cannot end is a kill.
const COUNTS: &str = "{\"caught\": 3, \"missed\": 1, \"uncovered\": 1}, 1 unviable, 2 classic";

/// Every verdict a sweep can reach, each from its own mutant: a kill, a
/// survivor a case reaches, a site no case reaches, a hang, and a mutant that
/// does not compile; then a second sweep over the same tree keeps every one,
/// knows the unviable mutant without building it, and reuses the reach record.
///
/// Fails by: an unviable mutant judged (it would survive), a hang read as a
/// kill, a site no case reaches judged by a run, a failed case read as a
/// survivor, the exit not saying a mutant survived, a second sweep that
/// rebuilds what the first proved unviable, a control run over cases no
/// judging run executes (C3), a new helper or const moving every key, a traced case keyed on a non-Rust file it never read, or
/// an executed function's non-body change moving none.
#[test]
fn a_sweep_judges_every_verdict_and_a_second_reuses_the_first() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded("mutate-schema-sweep");
    let file = listing("mutate-schema-listing");
    let sweep = || sweep_over(&repo, &file);
    let (code, said, err) = sweep();
    assert_eq!(
        code,
        Some(2),
        "the fixture's hang is caught (its control passes inside a fifth of the cut), so \
         nothing is left undecided and the survivor's 2 is the exit\n{said}\n{err}"
    );
    assert!(said.contains(COUNTS), "{said}\n{err}");
    for line in [
        "missed\tsurvive\n",
        "uncovered\tunreached\n",
        "1 mutant(s) caught by a hang",
        "build 1 refused 1 mutant(s), handed back 1 for a const caller",
        "classic\tconst-caller\n",
        "classic\tfield\n",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
    // OFF CI NO CASE IS RECORDED TWICE, so no stability is claimed: a line
    // reporting "stable for 0 case(s)" says a comparison ran that did not
    // (CLOUD-2789).
    assert!(!said.contains("reach stable"), "{said}\n{err}");
    let (code, again, err) = sweep();
    assert_eq!(code, Some(2), "{again}\n{err}");
    // NO BUILD ROUND REDISCOVERS WHAT THE FIRST SWEEP FOUND: the unviable
    // mutant and the const-caller hand-back are both journaled, so the second
    // sweep's first build is clean — once, the hand-back cost a refused build
    // on every sweep.
    for line in [
        "1 unviable, 1 handed back and 0 unprobed file(s) known from earlier runs",
        "build 1 clean, 1 unviable",
        // ALL FIVE: the hang is caught (CLOUD-2904), a decision, so it is
        // stored and reused like any kill. A timeout would decide nothing and
        // be judged again on every sweep (W1).
        "reused 5 of 5 verdict(s)",
        COUNTS,
        // NO CONTROL FOR WHAT NO RUN EXECUTES (CLOUD-2253, C3): every
        // mutant is decided by its journal, so no case is controlled.
        "control ran 0 of the 0 case(s) still to judge",
    ] {
        assert!(again.contains(line), "{line:?} in {again}\n{err}");
    }
}

/// One `__mutate-schema` sweep of `file`'s listing over `repo`: its exit
/// code, stdout and stderr. OFF CI (CLOUD-2850): under `CI` no stored verdict
/// answers, and these cases are about the ones that do.
fn sweep_over(repo: &std::path::Path, file: &str) -> (Option<i32>, String, String) {
    let output = crate::common::in_process()
        .args(["__mutate-schema", file, "2"])
        .current_dir(repo)
        .env_remove("CI")
        .streamed_output()
        .expect("run batten");
    let said = common::stdout(&output);
    (output.status.code(), said, common::stderr(&output))
}

/// A sweep over `before`, then `change` written to the tree, then the sweep
/// that change is judged by: its exit code, stdout and stderr. Each change
/// below is judged against the sweep just before it, which is all any of
/// them reads (CLOUD-2904: chained in one case, the six sweeps ran past
/// nextest's kill).
fn swept_across(
    name: &str,
    before: &str,
    change: impl FnOnce(&std::path::Path),
) -> (Option<i32>, String, String) {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded_with(name, before);
    let file = listing(&format!("{name}-listing"));
    let (code, said, err) = sweep_over(&repo, &file);
    assert_eq!(code, Some(2), "{said}\n{err}");
    change(&repo);
    sweep_over(&repo, &file)
}

/// `LIB` with `five`'s body respelled: an edit to a function a case runs.
fn edited() -> String {
    LIB.replace("    5\n}", "    4 + 1\n}")
}

/// [`edited`] grown by a function no case runs, with a doc comment, and a
/// const no case names.
fn grown() -> String {
    format!(
        "{}/// A helper no case runs.\npub fn helper(x: u8) -> u8 {{\n    x\n}}\n\
         pub const UNNAMED: u8 = 7;\n",
        edited()
    )
}

/// THE SOUNDNESS CASE (Ekstazi; RTS++): an edit to a function a case
/// executes, though it is neither the mutated function nor the test, moves
/// that case's key. `adds` calls `five`, so the two mutants it reaches are
/// judged again; the three no case running `five` reaches are reused.
#[test]
fn an_edit_to_an_executed_function_moves_the_cases_running_it() {
    let (code, third, err) = swept_across("mutate-schema-edit", LIB, |repo| {
        common::write(repo, "src/lib.rs", &edited());
    });
    assert_eq!(code, Some(2), "{third}\n{err}");
    assert!(third.contains("reused 3 of 5 verdict(s)"), "{third}\n{err}");
    // ONLY `adds`, whose digest moved, is controlled again: the cases of the
    // three reused verdicts are run by nothing.
    assert!(
        third.contains("control ran 1 of the 1 case(s) still to judge"),
        "{third}\n{err}"
    );
    assert!(
        third.contains("reach carried 2 case(s) across the change"),
        "only adds, which runs five, is recorded again: {third}"
    );
    // HOW MANY IT OPENED, OF HOW MANY HELD (CLOUD-2959 part 6): the record
    // whose function is gone never reaches `recompute`; every other one does
    // today, so a skip shows here as a smaller first number.
    assert!(
        third.contains("reach carry: opened 2 of 3 record(s)"),
        "{third}"
    );
    assert!(third.contains(COUNTS), "{third}");
}

/// THE REUSE CASE: a new function no case runs, with a doc comment, and a new
/// const no case names move no key: a function is its own probe's, and a
/// const keys only the cases whose functions name it.
#[test]
fn an_added_item_no_case_runs_moves_no_key() {
    let (code, fourth, err) = swept_across("mutate-schema-grown", &edited(), |repo| {
        common::write(repo, "src/lib.rs", &grown());
    });
    assert_eq!(code, Some(2), "{fourth}\n{err}");
    assert!(
        fourth.contains("reach carried 3 case(s) across the change"),
        "an added item re-records no case: {fourth}"
    );
    // Every verdict, the caught hang's included (CLOUD-2904): nothing moved.
    assert!(
        fourth.contains("reused 5 of 5 verdict(s)"),
        "{fourth}\n{err}"
    );
}

/// AND ITS SOUNDNESS HALF: what leaves the skeleton is in the item's probe, so
/// a change to `five` outside its body still moves the cases running it.
#[test]
fn a_change_outside_an_executed_body_moves_the_cases_running_it() {
    let (code, fifth, err) = swept_across("mutate-schema-inlined", &grown(), |repo| {
        let inlined = grown().replace("pub fn five()", "#[inline(never)]\npub fn five()");
        common::write(repo, "src/lib.rs", &inlined);
    });
    assert_eq!(code, Some(2), "{fifth}\n{err}");
    assert!(fifth.contains("reused 3 of 5 verdict(s)"), "{fifth}\n{err}");
    assert!(
        fifth.contains("reach carried 2 case(s) across the change"),
        "{fifth}"
    );
}

/// THE CASE #1276 PAID SIX HOURS FOR: a non-Rust file no case reads. A traced
/// case keys on the files it touched, so every verdict is reused; untraced,
/// every case keys on every non-Rust file and is judged again.
#[test]
fn a_file_no_traced_case_reads_moves_no_key() {
    let (code, sixth, err) = swept_across("mutate-schema-notes", LIB, |repo| {
        common::write(repo, "notes.txt", "a note no case reads\n");
    });
    assert_eq!(code, Some(2), "{sixth}\n{err}");
    assert_eq!(
        sixth.contains("reused 5 of 5 verdict(s)"),
        traced(),
        "traced: {}\n{sixth}\n{err}",
        traced()
    );
    let carried = if traced() {
        "reach carried 3 case(s)"
    } else {
        "reach carried 0 case(s)"
    };
    assert!(sixth.contains(carried), "{carried:?} in {sixth}");
}

/// A fixture case that, when `BATTEN_FIXTURE_STOP` is set, SIGKILLs the sweep
/// above it — and every process between — before it reaches its end-of-run
/// seal: a kill partway through reach, at a point name order makes exact.
/// It runs `five` first, so the edit that moves `adds` moves it too and it is
/// recorded again rather than carried; `five` holds no mutant, so no verdict
/// changes. Unset, it passes having done only that.
///
/// IT KILLS ONLY BEHIND FINISHED SIBLINGS: a sibling case's record without its
/// `done` means a case still runs beside the stopper, so the kill would land
/// at no exact point. The stopper then panics, saying so, instead of killing.
const STOPPER: &str = "    #[test]\n    fn zz_stop() {\n\
        assert_eq!(super::five(), 5);\n\
        if std::env::var(\"BATTEN_FIXTURE_STOP\").ok().is_none() {\n            return;\n        }\n\
        let mine = std::path::PathBuf::from(std::env::var(\"BATTEN_MUTANT_RECORD\").ok().map(std::ffi::OsString::from).unwrap());\n\
        for entry in std::fs::read_dir(mine.parent().unwrap()).unwrap() {\n\
            let dir = entry.unwrap().path();\n\
            if dir != mine && dir.join(\"case\").is_file() {\n\
                assert!(dir.join(\"done\").is_file(), \"a case still running beside the stopper: {}\", dir.display());\n\
            }\n\
        }\n\
        let (mut pid, mut chain) = (std::process::id(), Vec::new());\n\
        loop {\n\
            let status = std::fs::read_to_string(format!(\"/proc/{pid}/status\")).unwrap();\n\
            let parent: u32 = status.lines().find_map(|l| l.strip_prefix(\"PPid:\")).unwrap().trim().parse().unwrap();\n\
            assert!(parent > 1, \"no sweep above this case\");\n\
            chain.push(parent);\n\
            let cmdline = std::fs::read(format!(\"/proc/{parent}/cmdline\")).unwrap();\n\
            if String::from_utf8_lossy(&cmdline).contains(\"__mutate-schema\") {\n                break;\n            }\n\
            pid = parent;\n\
        }\n\
        for pid in chain.iter().rev() {\n\
            let _ = std::process::Command::new(\"kill\").args([\"-9\", &pid.to_string()]).status();\n\
        }\n    }\n";

/// A sweep killed partway through reach keeps every case it finished: the next
/// sweep seals what the stopped one left, against the snapshot it ran over, and
/// carries it across a head that moved meanwhile.
///
/// Fails by: a finished case's record lost to the kill (it records again, so
/// fewer are carried), a leftover sealed over the wrong snapshot (its digest
/// moves, so it is not carried), or verdicts that differ from an unkilled run.
/// A SWEEP UNDER A LAP SAYS IT MOVED (CLOUD-2369): one `mutant:changed` step
/// outlasted the 240-beat stall bound on #1276 while judging, and the lap was
/// cancelled as stalled. Each progress line is the supervising task's `Sig`.
#[test]
fn a_sweep_under_a_supervising_task_moves_its_signal() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded("mutate-schema-signal");
    let file = listing("mutate-schema-signal-listing");
    let registered =
        crate::common::run_in_output(&repo, ["task", "register", "land", "515151", "verify"])
            .expect("register the supervising task");
    assert!(
        registered.status.success(),
        "{}",
        common::stderr(&registered)
    );
    // PROCESS-BOUNDARY: the sweep's progress names its task in the repository
    // at the process's working directory (`step::advanced` reads `.`), so in
    // process the signal lands in the checkout running the tests, never the
    // fixture's task. Moves in process with task 58's root-as-a-value (the 50
    // `progress!` sites in 27 functions, by recipe).
    let output = crate::common::spawned_batten()
        .args(["__mutate-schema", &file, "2"])
        .env("BATTEN_TASK_PID", "515151")
        .current_dir(&repo)
        .streamed_output()
        .expect("run the sweep");
    let said = common::stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(2),
        "{said}\n{}",
        common::stderr(&output)
    );
    // EVERY SWEEP LINE ADVANCES THE STEP (9f8b61051), the closing summary
    // included, so the signal is whichever progress line came last, never a
    // fixed one. Judging still has to have been said along the way.
    assert!(
        said.lines()
            .any(|line| line.starts_with("mutate schema: judged 5/5")),
        "the sweep says its judging: {said}"
    );
    let last = said
        .lines()
        .rfind(|line| line.starts_with("mutate schema: ") || line.starts_with("mutate sweep: "));
    assert!(last.is_some(), "the sweep printed progress: {said}");
    assert_eq!(
        batten::task::read_field(&repo.join(".git"), "515151", "sig").as_deref(),
        last,
        "the last progress line is the task's signal: {said}"
    );
}

/// A library one of whose cases fails before any mutant is switched in, and
/// reaches some sites but not others.
const RED_LIB: &str = "pub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n\
pub fn same(a: u8, b: u8) -> bool {\n    a == b\n}\n\
pub fn broken() -> u8 {\n    1\n}\n\
pub fn id(x: u8) -> u8 {\n    x\n}\n\
#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n\
    #[test]\n    fn compares() {\n        assert!(super::same(1, 1));\n    }\n\
    #[test]\n    fn ids() {\n        let _ = super::id(1);\n    }\n\
    #[test]\n    fn red() {\n        let _ = super::add(1, 1) + super::broken() + super::id(0);\n\
        panic!(\"red before any mutant\");\n    }\n}\n";

/// The listing over [`RED_LIB`], one mutant per rule.
fn red_listing(name: &str) -> String {
    let listing = batten_facts::json::json!([
        mutant(
            "kill",
            "BinaryOperator",
            "*",
            [2, 7, 2, 8],
            ("add", "-> u8", [1, 1, 3, 2])
        ),
        mutant(
            "survive",
            "BinaryOperator",
            "<=",
            [5, 7, 5, 9],
            ("same", "-> bool", [4, 1, 6, 2]),
        ),
        mutant(
            "poisoned",
            "FnValue",
            "0",
            [8, 5, 8, 6],
            ("broken", "-> u8", [7, 1, 9, 2]),
        ),
        mutant(
            "shielded",
            "FnValue",
            "0",
            [11, 5, 11, 6],
            ("id", "-> u8", [10, 1, 12, 2]),
        ),
    ]);
    let file = common::scratch(name).join("listing.json");
    std::fs::write(&file, listing.to_string()).unwrap();
    file.to_string_lossy().into_owned()
}

/// A CASE RED BEFORE ANY MUTANT POISONS ONLY WHAT IT REACHES (#1276: four red
/// cases out of ~10,500 left 12,452 mutants with no verdict). The red case is
/// a finding and never a kill; a mutant it does not reach is judged from its
/// green cases; a green kill stands whatever red case also reaches the site;
/// and a mutant a red case reaches that no green case kills is listed as
/// unjudged beside the survivors. The exit stays non-zero while one is red,
/// and a second sweep over the same tree keeps all of it: the red case is
/// never sealed as passing and carried past its failure.
///
/// Fails by: one red case refusing the whole sweep, the red case counted as
/// the kill of a mutant it reaches, a red-reached mutant read as caught,
/// missed or uncovered, a red case missing from the report, a zero exit, or a
/// second sweep carrying the red case as passed.
#[test]
fn a_red_baseline_case_poisons_only_the_mutants_it_reaches() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded_with("mutate-schema-red", RED_LIB);
    let file = red_listing("mutate-schema-red-listing");
    let sweep = || {
        let output = common::run(&repo, &["__mutate-schema", &file, "2"]);
        let said = common::stdout(&output);
        (output.status.code(), said, common::stderr(&output))
    };
    let (code, said, err) = sweep();
    assert_eq!(code, Some(2), "a red baseline case exits 2\n{said}\n{err}");
    for line in [
        "baseline-red\tfix tests::red\t",
        "red before any mutant",
        "missed\tsurvive\n",
        "unjudged (baseline-red: fix tests::red)\tpoisoned\n",
        "unjudged (baseline-red: fix tests::red)\tshielded\n",
        "{\"caught\": 1, \"missed\": 1, \"unjudged\": 2}, 0 unviable, 0 classic",
        "mutate schema: 1 baseline-red case(s), 2 unjudged mutant(s)",
    ] {
        assert!(said.contains(line), "{line:?} in {said}\n{err}");
    }
    assert!(!said.contains("\tkill\n"), "the green kill stands: {said}");
    let (code, again, err) = sweep();
    assert_eq!(code, Some(2), "{again}\n{err}");
    // A RED RUN IS SEALED (CLOUD-2959): the second sweep runs no case, the red
    // one included, and its record still names the red.
    assert!(!again.contains("reach runs"), "{again}\n{err}");
    for line in [
        "baseline-red\tfix tests::red\t",
        "unjudged (baseline-red: fix tests::red)\tpoisoned\n",
        "{\"caught\": 1, \"missed\": 1, \"unjudged\": 2}",
    ] {
        assert!(again.contains(line), "{line:?} in {again}\n{err}");
    }
    // FIXED, THE POISONED MUTANTS ARE JUDGED: nothing it said stands.
    let fixed = RED_LIB.replace("panic!(\"red before any mutant\");\n", "");
    assert_ne!(fixed, RED_LIB, "the fix removes the panic");
    common::write(&repo, "src/lib.rs", &fixed);
    let (code, third, err) = sweep();
    assert_eq!(code, Some(2), "{third}\n{err}");
    assert!(!third.contains("baseline-red"), "{third}\n{err}");
    assert!(!third.contains("unjudged"), "{third}\n{err}");
    assert!(
        third.contains("{\"caught\": 1, \"missed\": 3}"),
        "{third}\n{err}"
    );
}

/// A library with one case red only under the judge's own environment, and
/// one that needs its fixture directory inside the tree it was built from and
/// its temp directory outside it, as a plain run has them (CLOUD-2789).
const JUDGE_LIB: &str = "pub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n\
pub fn sneak() -> u8 {\n    1\n}\n\
pub fn three() -> u8 {\n    3\n}\n\
#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n\
    #[test]\n    fn envy() {\n        let _ = super::add(1, 1) + super::sneak();\n\
        assert!(std::env::var(\"BATTEN_MUTANT\").ok().is_none(), \"red under the judge\");\n    }\n\
    #[test]\n    fn intree() {\n        assert_eq!(super::three(), 3);\n\
        if std::env::var(\"BATTEN_MUTANT\").ok().is_some() {\n\
            let tree = std::fs::canonicalize(env!(\"CARGO_MANIFEST_DIR\")).unwrap();\n\
            let fixtures = std::env::var(\"BATTEN_TEST_TMPDIR\").ok().map(std::ffi::OsString::from).expect(\"a fixture root\");\n\
            let fixtures = std::fs::canonicalize(fixtures).unwrap();\n\
            assert!(fixtures.starts_with(&tree), \"{} outside {}\", fixtures.display(), tree.display());\n\
            let tmp = std::fs::canonicalize(std::env::temp_dir()).unwrap();\n\
            assert!(!tmp.starts_with(&tree), \"{} inside {}\", tmp.display(), tree.display());\n\
        }\n    }\n}\n";

/// A JUDGING RUN'S OWN ENVIRONMENT GETS A CONTROL (W2): a case green under
/// reach but red under the judge's argv and env with no mutant active would
/// read as the kill of every mutant it reaches. One null-mutant run per sweep
/// finds it, and it is excluded exactly as a baseline-red case is; and the
/// judge's fixtures sit inside the mirror, so a case that needs its tree
/// around them kills its mutant there, while its temp directory stays outside
/// it, where a case that needs no checkout around its scratch finds none.
///
/// Fails by: the judge-only red case read as a kill (no control), it missing
/// from the report, or the in-tree case red under the judge (its fixtures
/// outside the mirror, or its temp directory inside it, CLOUD-2789), which
/// would leave `inner` unjudged.
#[test]
fn a_null_mutant_control_excludes_a_case_red_only_under_the_judge() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded_with("mutate-schema-control", JUDGE_LIB);
    let listing = batten_facts::json::json!([
        mutant(
            "kill",
            "BinaryOperator",
            "*",
            [2, 7, 2, 8],
            ("add", "-> u8", [1, 1, 3, 2])
        ),
        mutant(
            "sneaky",
            "FnValue",
            "0",
            [5, 5, 5, 6],
            ("sneak", "-> u8", [4, 1, 6, 2])
        ),
        mutant(
            "inner",
            "FnValue",
            "0",
            [8, 5, 8, 6],
            ("three", "-> u8", [7, 1, 9, 2])
        ),
    ]);
    let file = common::scratch("mutate-schema-control-listing").join("listing.json");
    std::fs::write(&file, listing.to_string()).unwrap();
    let output = common::run(&repo, &["__mutate-schema", &file.to_string_lossy(), "2"]);
    let (said, err) = (common::stdout(&output), common::stderr(&output));
    assert_eq!(output.status.code(), Some(2), "{said}\n{err}");
    for line in [
        "baseline-red\tfix tests::envy\tred under the judge\n",
        "unjudged (baseline-red: fix tests::envy)\tsneaky\n",
        "{\"caught\": 2, \"unjudged\": 1}",
        "mutate schema: control run found 1 case(s) red under the judge",
    ] {
        assert!(said.contains(line), "{line:?} in {said}\n{err}");
    }
}

#[test]
fn a_sweep_killed_in_reach_keeps_every_case_it_finished() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let _ = common::require_bin("nextest", "cargo-nextest");
    let lib = {
        let end = LIB
            .rfind("\n}\n")
            .expect("the tests module closes the library");
        format!("{}\n{STOPPER}}}\n", &LIB[..end])
    };
    let repo = seeded_with("mutate-schema-killed", &lib);
    // ONE CASE AT A TIME, IN NAME ORDER: `adds`, `compares`, `triples`, then
    // the stopper — so the kill lands at the same case on every run. PINNED IN
    // THE FIXTURE'S COMMITTED NEXTEST CONFIG, which the reach run's own config
    // is built on (`cover::wrapped_config`), and never by `NEXTEST_TEST_THREADS`:
    // a suite run inherits no `NEXTEST_*` (`mutate::SUITE_SCRUBBED`), so that pin
    // never reached the cases, they ran side by side, and under load the stopper
    // killed `adds` while it still sealed its record (CLOUD-2789).
    let config =
        batten::fsio::stream::source_text(repo.join(".config/nextest.toml")).expect("the config");
    common::write(
        &repo,
        ".config/nextest.toml",
        &format!("[profile.default]\ntest-threads = 1\n\n{config}"),
    );
    common::git_in(&repo, &["commit", "-qam", "one case at a time"]);
    let file = listing("mutate-schema-killed-listing");
    let stopped = || {
        // PROCESS-BOUNDARY: the fixture's stopper SIGKILLs its sweep by walking
        // its parent chain; in process that sweep is this test harness, so no
        // sweep is killed. Owed a sweep kill point (CLOUD-2904 task 58).
        let mut command = common::spawned_batten();
        command
            .args(["__mutate-schema", &file, "2"])
            .current_dir(&repo)
            .env("BATTEN_FIXTURE_STOP", "1");
        let output = command.streamed_output().expect("run batten");
        let said = common::stdout(&output);
        (output.status.code(), said, common::stderr(&output))
    };
    let in_process = || {
        batten::own_image::run_as(std::path::Path::new(common::batten_exe()));
        let mut said = Vec::new();
        // SEALED AS THE DOOR SEALS (CLOUD-2904 AU30): unsealed, the sweep keyed
        // its records under the test runner's own code-generation variables
        // (`build_flags`), the spawned sweep under the case's, and neither
        // carried the other's records (format b26a… against 6116…).
        let code = batten_ambient::host::with_env(common::case_env(), || {
            batten::mutate::schema::swept_in(
                &batten::run_cache::ParseCache::off(),
                &batten::mutate::schema::RunSuite::default(),
                &repo,
                (&file, 2, batten::mutate::schema::REACH_PUBLISH_FLOOR),
                &mut said,
            )
        });
        batten_facts::unit_store::forget_all_shared();
        (
            Some(i32::from(code)),
            String::from_utf8_lossy(&said).into_owned(),
            String::new(),
        )
    };
    let (code, first, err) = in_process();
    assert_eq!(code, Some(2), "{first}\n{err}");
    assert!(first.contains(COUNTS), "{first}\n{err}");
    // The head moves under `adds` (it runs `five`), and the stopper fires once
    // `adds` has re-recorded and the two carried cases have been skipped.
    let edited = lib.replace("    5\n}", "    4 + 1\n}");
    common::write(&repo, "src/lib.rs", &edited);
    let (code, killed, killed_err) = stopped();
    let err = &killed_err;
    assert!(
        !format!("{killed}{err}").contains("a case still running beside the stopper"),
        "the cases ran side by side: {killed}\n{err}"
    );
    assert_ne!(code, Some(0), "{killed}\n{err}");
    assert_ne!(code, Some(2), "the sweep never reported: {killed}\n{err}");
    assert!(
        !killed.contains(COUNTS),
        "killed before any verdict: {killed}"
    );
    // And moves again, by nothing any case runs.
    let grown = format!("{edited}pub fn helper(x: u8) -> u8 {{\n    x\n}}\n");
    common::write(&repo, "src/lib.rs", &grown);
    let (code, third, err) = in_process();
    assert_eq!(code, Some(2), "{third}\n{err}");
    for line in [
        "sealed 1 case(s) a stopped run finished",
        "reach carried 3 case(s)",
        COUNTS,
    ] {
        assert!(
            third.contains(line),
            "{line:?} in {third}\n{err}\n-- the killed run --\n{killed}\n{killed_err}"
        );
    }
}

/// The crates in the longest chain from `name` down through `deps`, `name`
/// counted, memoised in `seen`.
fn depth(
    name: &str,
    deps: &std::collections::BTreeMap<String, Vec<String>>,
    seen: &mut std::collections::BTreeMap<String, usize>,
) -> usize {
    if let Some(known) = seen.get(name) {
        return *known;
    }
    let below = deps
        .get(name)
        .into_iter()
        .flatten()
        .map(|dep| depth(dep, deps, seen))
        .max()
        .unwrap_or(0);
    seen.insert(name.to_owned(), below + 1);
    below + 1
}

/// The longest chain of workspace crates whose builds gate one another, in
/// this repository's own workspace: the crates under `crates/` and their
/// `path` dependencies on one another.
///
/// WHAT GATES, NOT EVERY EDGE (#1276, 16 Dec):
/// - A dev-dependency ends a chain and never links one: nothing depends on a
///   crate's tests, so it lengthens only that crate's own test build.
/// - The hakari crate holds no code, so no mutant lands in it and it never
///   refuses; counting it put a link in every chain that no round waits on.
///
/// Counting both read 8 where the measured listing's chain is 6.
fn workspace_chain() -> usize {
    /// The crate `cargo hakari` generates: dependency features only, no code.
    const CODELESS: &str = "workspace-hack";
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .to_path_buf();
    let path_deps = |manifest: &toml::Table, tables: &[&str]| -> Vec<String> {
        tables
            .iter()
            .filter_map(|table| manifest.get(*table).and_then(toml::Value::as_table))
            .flat_map(|table| table.iter())
            .filter(|(dep, spec)| spec.get("path").is_some() && *dep != CODELESS)
            .map(|(dep, _)| dep.clone())
            .collect()
    };
    let mut deps: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut dev: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(&crates).unwrap().flatten() {
        let Ok(text) = batten::fsio::stream::source_text(entry.path().join("Cargo.toml")) else {
            continue;
        };
        let manifest: toml::Table = text.parse().expect("a manifest");
        let name = manifest["package"]["name"].as_str().unwrap().to_owned();
        if name == CODELESS {
            continue;
        }
        deps.insert(
            name.clone(),
            path_deps(&manifest, &["dependencies", "build-dependencies"]),
        );
        dev.insert(name, path_deps(&manifest, &["dev-dependencies"]));
    }
    let mut seen = std::collections::BTreeMap::new();
    let names: Vec<String> = deps.keys().cloned().collect();
    names
        .iter()
        .map(|name| {
            let built = depth(name, &deps, &mut seen);
            // THE CRATE'S OWN TESTS wait on its dev-dependencies, and end there.
            let tested = dev
                .get(name)
                .into_iter()
                .flatten()
                .map(|on| depth(on, &deps, &mut seen) + 1)
                .max()
                .unwrap_or(0);
            built.max(tested)
        })
        .max()
        .unwrap_or(0)
}

/// THE ROUND BOUND COVERS THIS WORKSPACE (CLOUD-2882): a round sees a crate's
/// refusals only once every crate it depends on builds clean, so the rounds a
/// listing needs grow with the longest chain of workspace crates. #1276's
/// cold build was clean in round 11 over a six-crate chain, two rounds a
/// crate at most, and [`batten::mutate::schema::ROUNDS`] is that allowance.
///
/// Fails by: a crate split or a new dependency deepening the chain past what
/// the bound was measured to cover. That fails here, before every `mutants`
/// job fails at the cap; the remedy is a measured bound or a shallower
/// chain, never a raised cap alone. Also fails if the chain is read as empty.
#[test]
fn the_round_bound_covers_the_workspace_chain() {
    let chain = workspace_chain();
    assert!(
        chain >= 6,
        "ambient or fsio, facts, base, core, batten, codemods' tests: {chain}"
    );
    assert!(
        2 * chain <= batten::mutate::schema::ROUNDS,
        "a {chain}-crate chain needs up to {} rounds; the bound is {}",
        2 * chain,
        batten::mutate::schema::ROUNDS
    );
}

/// THE ROUND BOUND'S GUARANTEE (CLOUD-2882): crates that share no dependency
/// are refused in ONE round, however many there are and whichever cargo
/// starts first. Built one job at a time, `cargo test --no-run` stopped at the
/// first failed crate, so each independent crate cost its own round: #1276's
/// cold build took 11 and 12 rounds against a cap of 12.
///
/// Fails by: a second refusing round for the second crate, which is the
/// keep-going build gone; or a clean round that is not the second.
#[test]
fn independent_crates_are_refused_in_one_round() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = common::scratch_repo("mutate-schema-one-round");
    common::write(
        &repo,
        "Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"3\"\n",
    );
    common::write(
        &repo,
        ".config/nextest.toml",
        "[profile.mutants]\nfail-fast = true\n\
         slow-timeout = { period = \"2s\", terminate-after = 2 }\n",
    );
    let lib = "pub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n\
#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n}\n";
    let mut listed = Vec::new();
    for package in ["a", "b"] {
        common::write(
            &repo,
            &format!("{package}/Cargo.toml"),
            &format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        );
        common::write(&repo, &format!("{package}/src/lib.rs"), lib);
        let mut ill = mutant(
            &format!("ill-typed-{package}"),
            "FnValue",
            "\"x\"",
            [2, 5, 2, 10],
            ("add", "-> u8", [1, 1, 3, 2]),
        );
        ill["file"] = batten_facts::json::json!(format!("{package}/src/lib.rs"));
        ill["package"] = batten_facts::json::json!(package);
        listed.push(ill);
    }
    crate::common::commit_all(&repo, "seed");
    let file = common::scratch("mutate-schema-one-round-listing").join("listing.json");
    std::fs::write(&file, batten_facts::json::Value::Array(listed).to_string()).unwrap();
    let output = crate::common::in_process()
        .args(["__mutate-schema", &file.to_string_lossy(), "2"])
        .current_dir(&repo)
        .env_remove("CI")
        // ONE JOB, SO WHICH CRATE CARGO STARTS FIRST CANNOT MATTER: with
        // several, both refusals could land in one round by racing.
        .env("CARGO_BUILD_JOBS", "1")
        .streamed_output()
        .expect("run batten");
    let said = common::stdout(&output);
    let err = common::stderr(&output);
    for line in ["build 1 refused 2 mutant(s)", "build 2 clean, 2 unviable"] {
        assert!(said.contains(line), "{line:?} in {said}\n{err}");
    }
}

/// THE LAP OWNS THE BASE (CLOUD-2973): `mutant:changed` and a standalone
/// `mutant:rust` set no base of their own, so a caller's `BATTEN_LAP_BASE`
/// reaches both runners unchanged, and an engine whose `step lap-base` prints
/// no commit id (here a stub) leaves it unset rather than keyed on its output.
/// Fails by: a task setting its own base over the lap's, or `[env]` taking
/// whatever the exec printed.
///
/// THE STUB IS A `#!/bin/sh` SCRIPT, which only a unix host executes, so the
/// case returns early elsewhere and still compiles on every target (CLOUD-1148).
/// `MISE_TASK_SKIP_DEPENDS` reaches the nested `mise run` too, so neither
/// subtask provisions the pkl package this case never reads.
#[test]
fn the_laps_base_reaches_both_mutant_runners_and_no_task_sets_its_own() {
    if !cfg!(unix) {
        return;
    }
    let dir = common::scratch_repo("mutant-lap-base");
    let stub = dir.join("batten-stub");
    std::fs::write(
        &stub,
        "#!/bin/sh\nprintf 'base=[%s] argv=[%s]\\n' \"$BATTEN_LAP_BASE\" \"$*\"\n",
    )
    .expect("plant the stub engine");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
            .expect("make the stub executable");
    }
    let bin = stub.to_string_lossy().into_owned();
    let run = |task: &str, env: &[(&str, &str)]| {
        let mut all = vec![
            ("BATTEN_BIN", bin.as_str()),
            ("MISE_TASK_SKIP_DEPENDS", "1"),
        ];
        all.extend_from_slice(env);
        let output = common::mise_task(&dir, &format!("--skip-deps {task}"), &all, "");
        let said = common::stdout(&output);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{said}{}",
            common::stderr(&output)
        );
        said
    };
    let lap = "0123abcd0123abcd0123abcd0123abcd0123abcd";
    let said = run("mutant:changed", &[("BATTEN_LAP_BASE", lap)]);
    for runner in ["mutate sweep", "mutate cargo"] {
        let line = format!("base=[{lap}] argv=[{runner}]");
        assert!(said.contains(&line), "{line:?} in {said}");
    }
    let alone = run("mutant:rust", &[("BATTEN_LAP_BASE", lap)]);
    assert!(
        alone.contains(&format!("base=[{lap}] argv=[mutate cargo]")),
        "{alone}"
    );
    let unset = run("mutant:rust", &[]);
    assert!(unset.contains("base=[] argv=[mutate cargo]"), "{unset}");
}

/// The reach recorder refuses to run a case with nowhere to record it: a
/// wrapper run outside a reach run exits 101 and says why, never 0.
///
/// Fails by: `record` answering `Ok(0)` without running anything, which reads
/// as a passing case and seals a reach that recorded nothing (CLOUD-2789).
#[test]
fn a_record_run_with_no_reach_directory_fails() {
    let dir = common::Fixture::new("schema-record-no-reach").build();
    let ran = common::run(&dir, &[batten::mutate::schema::RECORD_ARG, "false"]);
    assert_eq!(ran.status.code(), Some(101), "{ran:?}");
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("no reach directory"),
        "{ran:?}"
    );
}

/// The library a whole-pass case judges: while the file `pin` stands beside
/// it, `two`'s only case pins its value, so each mutant cargo-mutants makes of
/// it is caught, and without it the case still runs `two`, so each survives
/// rather than goes unreached. The pin is not Rust, so moving it moves the tree and never
/// the patch.
const PASSING_LIB: &str = "pub fn two() -> u8 {\n    2\n}\n\
#[cfg(test)]\nmod tests {\n    #[test]\n    fn twos() {\n        \
let got = super::two();\n        \
if std::path::Path::new(\"pin\").exists() {\n            assert_eq!(got, 2);\n        }\n    }\n}\n";

/// `batten mutate cargo` over `repo`'s change since `base`, off CI.
fn cargo_sweep(repo: &std::path::Path, base: &str) -> (Option<i32>, String) {
    let output = crate::common::in_process()
        .forge(&crate::step_journal::mutants_release())
        .args(["mutate", "cargo"])
        .current_dir(repo)
        .env("MUTANT_RUNNERS", "cargo-mutants=**/*.rs")
        .env("BATTEN_LAP_BASE", base)
        // `mutant:rust`'s per-job cost, which a hand-back is sized by.
        .env("MUTANT_JOB_DISK_MB", "6200")
        .env("MUTANT_JOB_MEMORY_MB", "4000")
        .env("MUTANT_JUDGE_MEMORY_MB", "1")
        .env_remove("CI")
        .env_remove(batten::mutate::WHOLE_TREE)
        .streamed_output()
        .expect("run batten mutate cargo");
    let mut said = common::stdout(&output);
    said.push_str(&common::stderr(&output));
    (output.status.code(), said)
}

/// [`cargo_sweep`] as shard `shard` (`k/n`) of the judging.
fn cargo_sweep_on(repo: &std::path::Path, base: &str, shard: &str) -> (Option<i32>, String) {
    let output = crate::common::in_process()
        .forge(&crate::step_journal::mutants_release())
        .args(["mutate", "cargo"])
        .current_dir(repo)
        .env("MUTANT_RUNNERS", "cargo-mutants=**/*.rs")
        .env("BATTEN_LAP_BASE", base)
        .env("MUTANT_SHARD", shard)
        .env("MUTANT_JOB_DISK_MB", "6200")
        .env("MUTANT_JOB_MEMORY_MB", "4000")
        .env("MUTANT_JUDGE_MEMORY_MB", "1")
        .env_remove("CI")
        .env_remove(batten::mutate::WHOLE_TREE)
        .streamed_output()
        .expect("run batten mutate cargo");
    let mut said = common::stdout(&output);
    said.push_str(&common::stderr(&output));
    (output.status.code(), said)
}

/// A `mutate cargo` RUN OVER A TREE SEEN PASSING WHOLE IS ANSWERED (CLOUD-2253,
/// C7): a land lap's rerun over the same tree lists nothing, builds nothing
/// and reaches nothing. A file outside the patch that a case reads is a tree
/// that moved, judged again, and here the survivor it now lets through is
/// found.
///
/// Fails by: no pass record, so the second run lists and builds again; or a
/// record keyed on the patch alone, so the third run answers 0 over a tree
/// whose only case no longer pins the value.
#[test]
fn a_cargo_run_over_a_tree_seen_passing_whole_is_not_run_again() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let _ = common::scratch_state_root();
    let repo = seeded_with("mutate-cargo-pass", "pub fn one() -> u8 {\n    1\n}\n");
    common::write(
        &repo,
        "batten.toml",
        &format!("version = 1\n{}", crate::step_journal::MUTANTS_PROVISION),
    );
    common::write(&repo, "pin", "two\n");
    crate::common::commit_all(&repo, "provision and pin");
    let base = crate::common::head(&repo);
    let base = base.trim();
    common::write(&repo, "src/lib.rs", PASSING_LIB);
    common::git_in(&repo, &["commit", "-qam", "two"]);
    let answered = "mutate cargo: this tree passed whole";
    let (code, said) = cargo_sweep(&repo, base);
    assert_eq!(code, Some(0), "every mutant of `two` is caught\n{said}");
    assert!(!said.contains(answered), "{said}");
    let (code, said) = cargo_sweep(&repo, base);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains(answered),
        "the second run is answered\n{said}"
    );
    assert!(!said.contains("mutant(s) of"), "nothing is listed\n{said}");
    std::fs::remove_file(repo.join("pin")).expect("unpin");
    let (code, said) = cargo_sweep(&repo, base);
    assert!(
        !said.contains(answered),
        "a moved tree is judged again\n{said}"
    );
    assert_eq!(code, Some(2), "and its survivor found\n{said}");
}

/// A library whose `two` only a const calls, so every mutant of it is handed
/// back ([`seeded_with`]): `pins` kills each, `runs` reaches each and pins
/// nothing. `RUNS` is `runs`' body, which a case edits to move its digest.
fn handed_back_lib(runs: &str) -> String {
    format!(
        "pub const fn two() -> u8 {{\n    2\n}}\npub const TWO: u8 = two();\n\
         #[cfg(test)]\nmod tests {{\n    #[test]\n    fn pins() {{\n        \
         assert_eq!(super::TWO + super::two(), 4);\n    }}\n    #[test]\n    fn runs() {{\n        \
         {runs}\n    }}\n}}\n"
    )
}

/// A HAND-BACK IS JOURNALED BY ITS PAIRS (CLOUD-2253, C8), as a switched
/// mutant is: once `pins` killed it, an edit to `runs`, another case
/// observing it, decides it from that journaled kill with no mirror build,
/// where its key over every observing case moved and it built again.
///
/// Fails by: hand-backs keyed only on the whole observing set, so the second
/// run judges each again ("0 reused"); or a pair kill journaled for a case
/// that did not fail, which the first run's verdicts would contradict.
#[test]
fn a_hand_back_is_decided_by_its_journaled_pairs() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let _ = common::scratch_state_root();
    let repo = seeded_with("mutate-handback-pairs", "pub fn one() -> u8 {\n    1\n}\n");
    common::write(
        &repo,
        "batten.toml",
        &format!("version = 1\n{}", crate::step_journal::MUTANTS_PROVISION),
    );
    crate::common::commit_all(&repo, "provision");
    let base = crate::common::head(&repo);
    let base = base.trim();
    common::write(
        &repo,
        "src/lib.rs",
        &handed_back_lib("let _ = super::two();"),
    );
    common::git_in(&repo, &["commit", "-qam", "two"]);
    let (code, said) = cargo_sweep(&repo, base);
    assert_eq!(code, Some(0), "`pins` kills every hand-back\n{said}");
    let judged = said
        .lines()
        .find(|line| line.contains("handed-back mutant(s) judged in place"))
        .unwrap_or_else(|| panic!("hand-backs judged\n{said}"))
        .to_owned();
    assert!(judged.ends_with(", 0 reused"), "{judged}\n{said}");
    let count = judged
        .split_whitespace()
        .nth(2)
        .expect("a count")
        .to_owned();
    common::write(
        &repo,
        "src/lib.rs",
        &handed_back_lib("let two = super::two();\n        let _ = two;"),
    );
    let (code, said) = cargo_sweep(&repo, base);
    assert_eq!(code, Some(0), "{said}");
    let reused = format!("{count} handed-back mutant(s) judged in place, {count} reused");
    assert!(said.contains(&reused), "{reused:?} in\n{said}");
}

/// A library whose `make` builds `P` through a struct expression with a base,
/// so cargo-mutants deletes each field of it: two hand-backs on adjacent
/// lines, and the one case runs `make` and pins nothing, so each survives.
const SIBLING_FIELDS_LIB: &str = "#[derive(Default)]\npub struct P {\n    pub a: u8,\n    pub b: u8,\n}\n\
pub fn make() -> P {\n    P {\n        a: 1,\n        b: 2,\n        ..Default::default()\n    }\n}\n\
#[cfg(test)]\nmod tests {\n    #[test]\n    fn makes() {\n        let _ = super::make();\n    }\n}\n";

/// EVERY HAND-BACK VERDICT REACHES THE TALLY, ONCE (CLOUD-2253): two field
/// deletions on adjacent lines of one struct expression are each handed
/// back, and a hand-back's run judges its sibling beside it, since
/// cargo-mutants applies no `--re` to a field deletion. Unsharded, the final
/// list names every survivor and the count holds every one; across shards,
/// each survivor is listed by exactly one shard and the shards' counts sum,
/// whichever shard's run happened to print its sibling's MISSED.
///
/// Fails by: a handed-back survivor dropped from the final list or count, as
/// bootstrap shard 3/8 read `schema.rs:8992`, so a lap's exit could read green
/// over it; or one counted by two shards.
#[test]
fn every_handed_back_survivor_is_listed_and_counted_once() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let _ = common::scratch_state_root();
    let repo = seeded_with("mutate-handback-tally", "pub fn one() -> u8 {\n    1\n}\n");
    common::write(
        &repo,
        "batten.toml",
        &format!("version = 1\n{}", crate::step_journal::MUTANTS_PROVISION),
    );
    crate::common::commit_all(&repo, "provision");
    let base = crate::common::head(&repo);
    let base = base.trim();
    common::write(&repo, "src/lib.rs", SIBLING_FIELDS_LIB);
    common::git_in(&repo, &["commit", "-qam", "make"]);
    let survivors = |said: &str| -> Vec<String> {
        said.lines()
            .filter(|line| line.starts_with("missed\tsrc/lib.rs:"))
            .map(str::to_owned)
            .collect()
    };
    let missed = |said: &str| -> usize {
        let tally = said
            .lines()
            .find(|line| line.starts_with("mutate schema: {"))
            .unwrap_or_default();
        tally
            .split("\"missed\": ")
            .nth(1)
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|count| count.parse().ok())
            .unwrap_or(0)
    };
    let (code, said) = cargo_sweep(&repo, base);
    assert_eq!(code, Some(2), "every mutant of `make` survives\n{said}");
    let whole = survivors(&said);
    for field in ["a", "b"] {
        let deletion = format!("delete field {field} from struct P");
        assert!(
            whole.iter().any(|line| line.contains(&deletion)),
            "the survivor deleting `{field}` is listed\n{said}"
        );
    }
    assert_eq!(
        missed(&said),
        whole.len(),
        "the count holds every listed survivor\n{said}"
    );
    // THE SIBLING A RUN JUDGED IS SAID AS NO VERDICT, never left as a bare
    // MISSED for a reader to count.
    assert!(
        said.contains("'s run also judged src/lib.rs:8:9: delete field a"),
        "the sibling is named as no verdict\n{said}"
    );
    let mut listed = Vec::new();
    let mut counted = 0;
    for shard in 0..4 {
        let (_, said) = cargo_sweep_on(&repo, base, &format!("{shard}/4"));
        counted += missed(&said);
        listed.extend(survivors(&said));
    }
    listed.sort();
    let mut once = whole.clone();
    once.sort();
    assert_eq!(listed, once, "each survivor is listed by exactly one shard");
    assert_eq!(
        counted,
        whole.len(),
        "and the shards' counts sum to the whole's"
    );
}

/// What a killed sweep had made durable at the kill: the reach records done
/// passing, the passing controls and the verdicts its journal held.
#[derive(Debug, Default)]
struct AtKill {
    finished: usize,
    controls: usize,
    verdicts: usize,
}

/// [`AtKill`] read from the mirror state of `repo`'s sweeps.
fn at_kill(repo: &std::path::Path) -> AtKill {
    let target = batten::step_state::mirror_target(
        &batten_ambient::host::current().unwrap_or_default(),
        repo,
    )
    .expect("the mirror's target");
    let state = target
        .parent()
        .and_then(std::path::Path::parent)
        .expect("the mirror state");
    let finished = batten::mutate::schema::passed_count(
        &batten_facts::unit_store::OnDisk,
        &state.join("reach"),
    );
    let journal = batten::mutate::schema::journal_text(
        &batten_facts::unit_store::OnDisk,
        &state.join("verdicts"),
    );
    let field = |line: &str| line.split('\t').nth(1).unwrap_or_default().to_owned();
    let controls = journal
        .lines()
        .filter(|line| field(line).starts_with("control:"))
        .count();
    // BY MUTANT, NEVER BY LINE: a kill pair is journaled beside its verdict.
    let verdicts = journal
        .lines()
        .filter(|line| {
            matches!(
                field(line).as_str(),
                "caught" | "missed" | "uncovered" | "timeout"
            )
        })
        .filter_map(|line| line.split('\t').nth(2))
        .collect::<std::collections::BTreeSet<&str>>()
        .len();
    AtKill {
        finished,
        controls,
        verdicts,
    }
}

/// `line` with every ANSI escape sequence removed.
fn uncoloured(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for end in chars.by_ref() {
                if end.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The schema sweep over `file` in `repo`, `SIGKILL`ed with every process
/// below it, as a worker restart kills them, on the first line holding `at`
/// once a line holding `after` has been said (at once where `after` is
/// empty): whether the kill landed, and everything said until then.
///
/// NO CLOCK: the kill is the event a stage says, never a delay.
fn sweep_killed_on(
    repo: &std::path::Path,
    file: &str,
    (after, at): (&str, &str),
) -> (bool, String) {
    let mut armed = after.is_empty();
    sweep_killed_when(repo, file, |line| {
        let now = armed && line.contains(at);
        armed |= !after.is_empty() && line.contains(after);
        now
    })
}

/// [`sweep_killed_on`], killed on the first line `kill` answers true for,
/// each line handed to it in the order said.
fn sweep_killed_when(
    repo: &std::path::Path,
    file: &str,
    mut kill: impl FnMut(&str) -> bool,
) -> (bool, String) {
    // TWO PIPES, ONE ORDERED RECORD: stdout and stderr stay separate streams,
    // and `capture::interleave` keeps the order they arrived in across both,
    // so the lines below are the terminal's order with each line's stream
    // known.
    let (out, out_writer) = std::io::pipe().expect("a pipe for the sweep's stdout");
    let (err, err_writer) = std::io::pipe().expect("a pipe for the sweep's stderr");
    // PROCESS-BOUNDARY: the subject is a sweep process killed mid-reach, its
    // tree stopped by signal; the in-process door has no child to kill. Owed a
    // sweep kill point held to the kill_point contract (CLOUD-2904 task 58).
    let mut command = common::spawned_batten();
    command
        .args(["__mutate-schema", file, "2"])
        .current_dir(repo)
        .env_remove("CI")
        .stdout(out_writer)
        .stderr(err_writer);
    let mut child = command.spawn().expect("spawn the sweep");
    // The command holds the writing ends; dropping it leaves the child's
    // copies as the only ones, so the read ends at the child's exit.
    drop(command);
    let pid = i32::try_from(child.id()).expect("a pid");
    let (mut said, mut killed) = (String::new(), false);
    let _ = batten::capture::interleave(out, err, |_, line| {
        // NEXTEST COLOURS ITS CASE LINES: matched on the text, escapes off.
        let line = uncoloured(line);
        said.push_str(&line);
        said.push('\n');
        if !killed && kill(&line) {
            // EVERY PROCESS BELOW IT, STOPPED FIRST: a run that sets its own
            // group is no less killed by a restart.
            let _ = common::kill_tree(pid);
            killed = true;
        }
        false
    })
    .expect("read the sweep's two streams");
    let _ = child.wait();
    (killed, said)
}

/// The fixture sweep of [`seeded`], one case at a time so a kill lands at one
/// case, killed at `point` and relaunched: what it had made durable at the
/// kill, and what the relaunch said.
fn killed_and_relaunched(name: &str, point: (&str, &str)) -> (AtKill, String) {
    let (repo, file) = one_case_at_a_time(name);
    let (killed, before) = match point {
        ("", at) if at.starts_with("stage ") => stopped_at(&repo, &file, at),
        _ => sweep_killed_on(&repo, &file, point),
    };
    assert!(killed, "the sweep never said {point:?}:\n{before}");
    let durable = at_kill(&repo);
    (durable, relaunched(&repo, &file))
}

/// The fixture sweep over `file` in `repo`, run in this process and stopped
/// where it says `at` (`stage <name> took`): whether it stopped there, and
/// what it said before.
fn stopped_at(repo: &std::path::Path, file: &str, at: &str) -> (bool, String) {
    let stage = at.strip_suffix(" took").expect("a stage line ends in took");
    batten::own_image::run_as(std::path::Path::new(common::batten_exe()));
    let env = common::case_env().with_stops(batten_ambient::stops::Stops::at(stage));
    let mut said = Vec::new();
    // UNDER THE CASE'S SEALED ENVIRONMENT, as the relaunch through the door
    // runs (AU14): the journal is keyed by the environment, so a kill under
    // the host's and a relaunch under the case's shared no entry.
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        batten_ambient::host::with_env(env.clone(), || {
            batten::mutate::schema::swept_in(
                &batten::run_cache::ParseCache::off().with_host_env(env),
                &batten::mutate::schema::RunSuite::default(),
                repo,
                (file, 2, batten::mutate::schema::REACH_PUBLISH_FLOOR),
                &mut said,
            )
        })
    }));
    batten_facts::unit_store::forget_all_shared();
    let stopped = ended.is_err_and(|why| {
        why.downcast_ref::<batten_ambient::stops::Stopped>()
            .is_some()
    });
    (stopped, String::from_utf8_lossy(&said).into_owned())
}

/// [`seeded`] under `name`, its cases run one at a time so a kill lands at
/// one case, and its listing.
fn one_case_at_a_time(name: &str) -> (std::path::PathBuf, String) {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let _ = common::scratch_state_root();
    let repo = seeded(name);
    let config =
        batten::fsio::stream::source_text(repo.join(".config/nextest.toml")).expect("the config");
    common::write(
        &repo,
        ".config/nextest.toml",
        &format!("[profile.default]\ntest-threads = 1\n\n{config}"),
    );
    common::git_in(&repo, &["commit", "-qam", "one case at a time"]);
    let file = listing(&format!("{name}-listing"));
    (repo, file)
}

/// The fixture sweep over `file` in `repo`, run to its end: what it said,
/// once its exit and verdicts are checked.
fn relaunched(repo: &std::path::Path, file: &str) -> String {
    let output = crate::common::in_process()
        .args(["__mutate-schema", file, "2"])
        .current_dir(repo)
        .env_remove("CI")
        .streamed_output()
        .expect("relaunch the sweep");
    let said = common::stdout(&output);
    let err = common::stderr(&output);
    assert_eq!(output.status.code(), Some(2), "{said}\n{err}");
    assert!(
        said.contains(COUNTS),
        "the relaunch's verdicts: {said}\n{err}"
    );
    said
}

/// The number before `after` in the line of `said` that holds `holding`.
fn count_in(said: &str, holding: &str, after: &str) -> Option<usize> {
    let line = said.lines().find(|line| line.contains(holding))?;
    line.split(after)
        .nth(1)?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// What a relaunch redid, read from its own lines: no finished reach record
/// recorded again, no passing control run again, and no verdict judged again.
fn assert_nothing_finished_redone(durable: &AtKill, said: &str) {
    if let Some(before) = count_in(said, "reach runs", "case(s), ") {
        assert!(
            before >= durable.finished,
            "{durable:?}: the relaunch held fewer finished cases than the kill left\n{said}"
        );
    }
    // A CONTROL JOURNALED BEFORE THE KILL IS NEVER RUN AGAIN: where the killed
    // run had controlled every case it recorded, the relaunch controls none.
    let ran = count_in(said, "control ran", "control ran ").unwrap_or(0);
    if durable.finished > 0 && durable.controls >= durable.finished {
        assert_eq!(
            ran, 0,
            "{durable:?}: a control journaled before the kill ran again\n{said}"
        );
    }
    let reused = count_in(said, "mutate schema: reused", "reused ").unwrap_or(0);
    assert!(
        reused >= durable.verdicts,
        "{durable:?}: a verdict journaled before the kill was judged again\n{said}"
    );
}

/// CRASH-ONLY (CLOUD-2904): a sweep killed once its build is done, every
/// process at once as a worker restart kills them, relaunches to a build that
/// knows what the killed one found and the same verdicts.
///
/// Fails by: the build's discoveries lost with the kill, so the relaunch's
/// first build refuses the unviable mutant again.
#[test]
fn a_sweep_killed_after_its_build_rebuilds_nothing_it_found() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (durable, said) =
        killed_and_relaunched("mutate-crash-build", ("", "stage build outputs took"));
    assert!(
        said.contains("1 unviable, 1 handed back and 0 unprobed file(s) known from earlier runs"),
        "{said}"
    );
    assert_nothing_finished_redone(&durable, &said);
}

/// CRASH-ONLY (CLOUD-2904): a sweep killed mid-reach, behind its first
/// finished case, relaunches keeping that case: sealed or counted finished,
/// never recorded again.
///
/// Fails by: a finished record lost to the kill, or left unsealed and
/// recorded again by the relaunch.
#[test]
fn a_sweep_killed_mid_reach_records_no_finished_case_again() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (durable, said) = killed_and_relaunched("mutate-crash-reach", ("reach runs", "PASS ["));
    assert!(
        durable.finished >= 1,
        "a case finished before the kill: {durable:?}"
    );
    assert_nothing_finished_redone(&durable, &said);
}

/// CRASH-ONLY (CLOUD-2904): a sweep killed once reach is sealed relaunches
/// to a reach that starts no case.
///
/// Fails by: a sealed reach run again on the relaunch.
#[test]
fn a_sweep_killed_after_reach_starts_no_case_again() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (durable, said) =
        killed_and_relaunched("mutate-crash-sealed", ("", "stage reach seal took"));
    assert!(
        !said.contains("reach runs") || said.contains("reach runs 0 of"),
        "{said}"
    );
    assert_nothing_finished_redone(&durable, &said);
}

/// CRASH-ONLY (CLOUD-2904): a sweep killed once its control has run, and so
/// while it judges, relaunches to a control of no case and judges no
/// mutant again whose verdict it had journaled.
///
/// Fails by: the control's passes journaled only at the end of the sweep, or
/// a journaled verdict judged again.
#[test]
fn a_sweep_killed_while_judging_controls_nothing_and_rejudges_nothing() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (durable, said) = killed_and_relaunched("mutate-crash-judge", ("", "stage control took"));
    assert!(
        durable.controls >= 1,
        "the control was journaled: {durable:?}"
    );
    assert!(
        said.contains("control ran 0 of the"),
        "every case's passing control was journaled: {said}"
    );
    assert_nothing_finished_redone(&durable, &said);
}

/// CRASH-ONLY (CLOUD-2904): a sweep killed once every mutant is judged, and
/// a null lap over a finished sweep, relaunch to reuse every verdict, control
/// no case, start no reach case, and take the packed build as built.
///
/// Fails by: any finished unit redone on a relaunch that changed nothing.
#[test]
fn a_sweep_killed_after_judging_or_run_again_redoes_nothing() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (durable, said) = killed_and_relaunched("mutate-crash-judged", ("", "stage judging took"));
    assert!(
        durable.verdicts == 5,
        "every verdict was journaled: {durable:?}"
    );
    for line in [
        "reused 5 of 5 verdict(s)",
        "control ran 0 of the 0 case(s) still to judge",
        // NOTHING DERIVED AGAIN BEFORE IT JUDGES (CLOUD-2904): a finished
        // run's unsealable records and untakeable selection digests were
        // derived again on every relaunch, 837 s and 790 s on #1276.
        ", 0 tried",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
    assert!(
        !said.contains("leftovers derived"),
        "no leftovers derived again: {said}"
    );
    assert!(
        !said.contains("reach runs") || said.contains("reach runs 0 of"),
        "{said}"
    );
    assert_nothing_finished_redone(&durable, &said);
}

/// CRASH-ONLY, CONVERGING (CLOUD-2904): a reach killed again and again, each
/// time just after a case it had not finished before finishes, keeps every
/// finished case: each relaunch holds more finished than the one before, and
/// the last starts only what no kill left finished.
///
/// Fails by: a finished case lost to a kill, or recorded again by the next
/// run, so the finished count stalls and repeated preemptions never converge
/// (a looping lap preempting a seed that never finished).
#[test]
fn a_reach_killed_again_and_again_converges() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (repo, file) = one_case_at_a_time("mutate-crash-converge");
    let mut finished_before = Vec::new();
    for _ in 0..3 {
        let mut held: Option<usize> = None;
        let mut passed = 0;
        let (killed, _) = sweep_killed_when(&repo, &file, |line| {
            if held.is_none() {
                held = count_in(line, "reach runs", "case(s), ");
                return false;
            }
            if line.contains("PASS [") {
                passed += 1;
            }
            // THE FIRST CASE NO EARLIER RUN FINISHED: the finished ones run
            // first, in name order, and pass at once.
            held.is_some_and(|held| passed > held)
        });
        // A KILL CAN LAND A CASE LATE, so a run may find none left unfinished
        // past the one it starts on: it then runs to its end, converged.
        if !killed {
            break;
        }
        finished_before.push(held.expect("the reach line"));
    }
    assert!(
        !finished_before.is_empty(),
        "the reach was killed mid-run at least once"
    );
    assert!(
        finished_before.windows(2).all(|pair| pair[1] > pair[0]),
        "each relaunch holds more finished cases: {finished_before:?}"
    );
    let said = relaunched(&repo, &file);
    // WHERE THE RELAUNCH STILL RUNS REACH, IT STARTS ONLY WHAT NO KILL LEFT
    // FINISHED; a reach every kill already finished is resumed, not run.
    if let (Some(starts), Some(listed), Some(held)) = (
        count_in(&said, "reach runs", "reach runs "),
        count_in(&said, "reach runs", " of "),
        count_in(&said, "reach runs", "case(s), "),
    ) {
        assert!(held > *finished_before.last().unwrap(), "{said}");
        assert_eq!(
            starts,
            listed - held,
            "only what no kill left finished: {said}"
        );
    }
}

/// Fails by: reach record saying one time for the whole stage, so a lap that
/// spends 1,655 s re-running 30 cases cannot say which phase spent it
/// (CLOUD-2959): carry, listing, suite, collect and the stability compare each
/// say their own seconds.
#[test]
fn reach_record_prints_a_line_per_phase() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded("mutate-schema-phases");
    let file = listing("mutate-schema-phases-listing");
    let output = crate::common::in_process()
        .args(["__mutate-schema", &file, "2"])
        .current_dir(&repo)
        .env_remove("CI")
        .streamed_output()
        .expect("run batten");
    let said = common::stdout(&output);
    for phase in ["carry", "listing", "suite", "collect", "compare"] {
        let line = format!("mutate schema: stage reach {phase} took ");
        assert!(said.contains(&line), "{line:?} in {said}");
    }
    // NO LINE SUMS THE OTHERS (CLOUD-2904): `reach record` timed the whole
    // recording again, so carry 541 s and record 598 s read as 1,139 s.
    assert!(!said.contains("stage reach record took"), "{said}");
    assert!(said.contains("stage reach recorded took"), "{said}");
}

/// A reach suite seals its finished records while it runs and hands each
/// seal off (CLOUD-2994): with a floor of 2 over three cases, a seal at 2 or 3
/// and each one handed off; with the default floor, only the suite's end seals
/// and hands off, once (F3).
///
/// Fails by: the watcher never started or never fed, `next_seal` never true,
/// the hand-off's floor ignored, `handed` not called after a seal, the stop
/// flag never set (the join hangs), or the default floor read as 0 or 1.
#[test]
fn an_in_flight_seal_is_made_and_handed_off_during_the_suite() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let run = |name: &str, floor: Option<&str>| {
        let repo = seeded(name);
        let file = listing(&format!("{name}-listing"));
        let mut args = vec!["__mutate-schema", file.as_str(), "2"];
        args.extend(floor);
        let output = crate::common::in_process()
            .args(&args)
            .current_dir(&repo)
            .env_remove("CI")
            .env_remove("MUTANT_REACH_TWICE")
            .streamed_output()
            .expect("run batten");
        (common::stdout(&output), common::stderr(&output))
    };
    let sealed = |said: &str| -> Vec<String> {
        said.lines()
            .filter(|line| line.contains("reach sealed in flight at "))
            .map(str::to_owned)
            .collect()
    };
    // THE TWO RUNS AT ONCE (CLOUD-2904): each seeds its own repository and
    // shares nothing with the other, so neither can read the other's seals.
    let ((said, err), (said_default, err_default)) = batten_ambient::thread::both(
        || run("mutate-schema-in-flight", Some("2")),
        || run("mutate-schema-in-flight-default", None),
    );
    let at = sealed(&said);
    assert!(!at.is_empty(), "{said}\n{err}");
    assert!(
        at.iter()
            .all(|line| line.contains(" at 2 ") || line.contains(" at 3 ")),
        "{said}"
    );
    assert!(
        at.last().is_some_and(|line| line.contains(" at 3 ")),
        "{said}"
    );
    assert!(
        said.contains(&format!("reach handed {} in-flight seal(s)", at.len())),
        "{said}\n{err}"
    );
    // UNDER THE DEFAULT FLOOR ONLY THE SUITE'S END SEALS (F3): three cases
    // never reach it mid-suite, and the end hands the reach off once.
    let (said, err) = (said_default, err_default);
    let at = sealed(&said);
    assert_eq!(at.len(), 1, "{said}\n{err}");
    assert!(at[0].contains(" at 3 "), "{said}");
    assert!(
        said.contains("reach handed 1 in-flight seal(s)"),
        "{said}\n{err}"
    );
}

/// A carried pass's selection digest is taken through the run's store: the
/// second carry over helpers no case runs derives no case digest at all.
///
/// Fails by: `retest_carried` deriving every carried pass afresh with no
/// store, 11,800 derivations and most of a warm carry's 1,359 s (CLOUD-2904
/// loop c).
#[test]
fn a_carried_pass_takes_its_selection_digest_from_the_store() {
    let _ = common::require_bin("nextest", "cargo-nextest");
    let repo = seeded("mutate-schema-retest");
    let file = listing("mutate-schema-retest-listing");
    let sweep = || {
        let output = crate::common::in_process()
            .args(["__mutate-schema", &file, "2"])
            .current_dir(&repo)
            .env_remove("CI")
            .streamed_output()
            .expect("run batten");
        (common::stdout(&output), common::stderr(&output))
    };
    let (first, err) = sweep();
    assert!(first.contains("reach runs 3 of 3"), "{first}\n{err}");
    // EVERY SWEEP SAID ON A RED (CLOUD-2959): a full-suite red printed only
    // the failing sweep, so which key input moved since the one before could
    // not be read.
    let mut said_so_far = format!("--- sweep 1\n{first}");
    let lib = batten::fsio::stream::source_text(repo.join("src/lib.rs")).unwrap();
    for (at, helper) in ["unrun_first", "unrun_second"].into_iter().enumerate() {
        let grown = format!("{lib}pub fn {helper}(x: u8) -> u8 {{\n    x\n}}\n");
        common::write(&repo, "src/lib.rs", &grown);
        let (said, err) = sweep();
        said_so_far.push_str("--- sweep ");
        said_so_far.push_str(&(at + 2).to_string());
        said_so_far.push('\n');
        said_so_far.push_str(&said);
        said_so_far.push('\n');
        said_so_far.push_str(&err);
        assert!(said.contains("reach carried 3 case(s)"), "{said_so_far}");
        if at == 1 {
            assert!(
                said.contains("mutate schema: reach derived 0 case digest(s)"),
                "{said_so_far}"
            );
        }
    }
}

/// A comment added above every function moves no case's digest: the store
/// answers each one, and the carry derives none (CLOUD-2904 loop c).
///
/// Fails by: a key taken over a function's line, or over the whole tree, so
/// a one-line comment re-derived all 11,799 carried digests (1,261 s).
#[test]
fn a_comment_edit_derives_no_case_digest() {
    use batten::mutate::schema;
    // THE FIXTURE AS A TREE, NOT A BUILD: the reach records name the
    // functions each case ran by digest, and the store keys each case
    // digest on what the derivation reads, which no compiler is asked for.
    let root = common::scratch("mutate-schema-comment");
    common::write(&root, "src/lib.rs", LIB);
    let format = schema::Format {
        dirs: [(String::from("fix"), String::new())].into(),
        probed: [String::from("src/lib.rs")].into(),
        ..schema::Format::default()
    };
    let store = schema::Derived::at(&common::scratch("mutate-schema-comment-state"), "build");
    let none = std::collections::BTreeMap::new();
    let derive = || {
        let index = schema::dependency_index(
            &schema::Sources::new(&batten_ambient::host::HostEnv::default().sealed(), &root),
            &format,
        )
        .expect("index the fixture");
        let cases: std::collections::BTreeMap<schema::Case, schema::Ran> = [
            ("adds", &["adds", "add", "five"][..]),
            ("compares", &["compares", "same"][..]),
            ("triples", &["triples", "three"][..]),
        ]
        .into_iter()
        .map(|(case, ran)| {
            let functions = ran.iter().flat_map(|name| index.digests_of(name)).collect();
            (
                (format!("tests::{case}"), String::from("fix")),
                (functions, Some(std::collections::BTreeSet::new())),
            )
        })
        .collect();
        let sources =
            schema::Sources::new(&batten_ambient::host::HostEnv::default().sealed(), &root);
        let digests =
            schema::test_digests_stored(&sources, &index, &format.dirs, &cases, (&none, &store));
        assert!(digests.values().all(Option::is_some), "{digests:?}");
        sources.case_derivations()
    };
    assert_eq!(derive(), 3, "the first carry derives every case digest");
    common::write(
        &root,
        "src/lib.rs",
        &format!("// A note above it all.\n{LIB}"),
    );
    assert_eq!(
        derive(),
        0,
        "mutate schema: reach derived 0 case digest(s) the store did not hold"
    );
}

/// AN ORPHANED RECORDER ENDS ONLY THE SUITE IT STARTED UNDER (10 Dec, lap on
/// `dfc4445`): the owner watch sent `SIGTERM` to whatever `getppid()` named
/// once the owner was gone, and a recorder whose nextest had died with its seed
/// was by then reparented to the lap's child subreaper, so a case that kills a
/// seed mid-reach ended the lap's own `test:cargo` and `test:traced` (143).
/// Here this case is the subreaper, and the recorder's starting parent, an
/// `sh`, exits once the recorder is recording. Fails by: signalling the parent of the moment, which
/// ends this case with `SIGTERM`.
#[test]
fn an_orphaned_recorder_never_signals_its_new_parent() {
    // A child subreaper is linux's: off it the case abstains, and the body the compiler refuses
    // elsewhere is gated where it lives (`cfg!`, CLOUD-1148).
    if cfg!(target_os = "linux") {
        an_orphaned_recorder_never_signals_its_new_parent_on_linux();
    }
}

#[cfg(not(target_os = "linux"))]
fn an_orphaned_recorder_never_signals_its_new_parent_on_linux() {
    unreachable!("the case abstains off its platform");
}

#[cfg(target_os = "linux")]
fn an_orphaned_recorder_never_signals_its_new_parent_on_linux() {
    use std::io::BufRead as _;
    rustix::process::set_child_subreaper(Some(rustix::process::getpid())).expect("subreaper");
    let reach = common::scratch(&format!("orphaned-recorder-{}", std::process::id())).join("reach");
    std::fs::create_dir_all(&reach).unwrap();
    let mut owner = common::reader()
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("start the owner");
    // AN ORPHANER over the recorder, as a shell that backgrounds it, says its
    // pid, waits for a line and exits: the recorder is then reparented.
    let mut starter = common::orphaner_of(
        &[
            common::batten_exe().as_ref(),
            "__schema-record".as_ref(),
            "tail".as_ref(),
            "-f".as_ref(),
            "/dev/null".as_ref(),
        ],
        None,
        true,
    );
    starter
        .env(batten::mutate::schema::REACH, &reach)
        .env("BATTEN_SUITE_OWNER", owner.id().to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    std::os::unix::process::CommandExt::process_group(&mut starter, 0);
    let mut shell = starter.spawn().expect("start the shell");
    let group = shell.id();
    // The pid is the first line that parses as one: libtest's own lines come
    // first.
    let mut line = String::new();
    let mut said = std::io::BufReader::new(shell.stdout.take().expect("its stdout"));
    while line.trim().parse::<i32>().is_err() {
        line.clear();
        assert!(
            said.read_line(&mut line).expect("the recorder's pid") > 0,
            "the orphaner ended without a pid"
        );
    }
    // THE RECORDER STARTED UNDER ITS SHELL, as one starts under its nextest:
    // its record directory exists only once it is past its owner watch.
    while !std::fs::read_dir(&reach)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| entry.path().join("case").is_file())
    {
        std::thread::yield_now();
    }
    drop(shell.stdin.take());
    assert!(shell.wait().expect("the shell ends").success());
    let recorder = line.trim().parse::<i32>().expect("a pid");
    drop(owner.stdin.take());
    let _ = owner.wait();
    let status = rustix::process::waitpid(
        rustix::process::Pid::from_raw(recorder),
        rustix::process::WaitOptions::empty(),
    )
    .expect("wait for the recorder")
    .expect("it exited")
    .1;
    if let Some(leader) = rustix::process::Pid::from_raw(i32::try_from(group).expect("a pid")) {
        let _ = rustix::process::kill_process_group(leader, rustix::process::Signal::KILL);
    }
    assert_eq!(
        status.exit_status(),
        Some(3),
        "the recorder ends itself once its owner is gone"
    );
}

/// The declared sweep asks the RUN'S suite whether its runner answers (AU24),
/// never cargo directly: at this repository's root, where the real nextest
/// answers, a run handed a suite whose runner is absent is told so.
#[test]
fn a_declared_sweep_asks_the_runs_suite_whether_its_runner_answers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let absent = batten::mutate::schema::RunSuite::fake(Named("no runner"));
    let finding = batten::mutate::nextest_absent(&absent, root);
    assert!(
        finding.is_some_and(|finding| finding.to_string().contains(batten::mutate::NEXTEST)),
        "the run's suite said its runner is absent"
    );
}

/// A suite that answers every listing with its own name, as an error, so a
/// caller can tell which suite its run drove.
struct Named(&'static str);

impl batten::mutate::schema::Suite for Named {
    fn list(&self, _: &Path, _: &Path, _: Option<&Path>) -> anyhow::Result<String> {
        Err(anyhow::anyhow!(self.0))
    }

    fn compile(
        &self,
        _: &Path,
        _: &[String],
        _: &[(String, String)],
    ) -> anyhow::Result<batten::mutate::Ran> {
        Err(anyhow::anyhow!(self.0))
    }

    fn binaries(
        &self,
        _: (&Path, &Path, &Path),
        _: &std::collections::BTreeSet<&str>,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        Err(anyhow::anyhow!(self.0))
    }

    fn cases(
        &self,
        _: &Path,
        _: &Path,
        _: (&Path, &Path),
    ) -> Option<std::collections::BTreeSet<batten::mutate::schema::Case>> {
        None
    }

    fn run(
        &self,
        _: (&Path, &Path),
        _: &[String],
        _: &[(String, String)],
        _: Option<batten::capture::Watching<'_>>,
    ) -> anyhow::Result<batten::mutate::Ran> {
        Err(anyhow::anyhow!(self.0))
    }

    fn runner_answers(&self, _: &Path) -> bool {
        false
    }

    fn build_tests(
        &self,
        _: &Path,
        _: &[String],
        _: &[(String, String)],
    ) -> anyhow::Result<batten::mutate::Ran> {
        Err(anyhow::anyhow!(self.0))
    }

    fn prebuilt(&self, _: &Path, _: &[String], _: &[(String, String)]) -> Option<(String, String)> {
        None
    }
}

impl batten::mutate::schema::LapSuite for Named {
    fn build_archive(&self, _: &Path, _: &[String], _: &Path) -> Result<(), String> {
        Err(self.0.to_owned())
    }

    fn binaries(
        &self,
        _: &Path,
        _: &[String],
    ) -> Result<std::collections::BTreeMap<String, String>, String> {
        Err(self.0.to_owned())
    }

    fn run_journaled(
        &self,
        _: &Path,
        _: &batten::mutate::resume::JournaledRun,
    ) -> anyhow::Result<bool> {
        Err(anyhow::anyhow!(self.0))
    }
}

/// AU15 (CLOUD-2904): the suite is a value one run carries, never a slot the
/// process shares. Under the old `with_suite` slot two in-process runs drove
/// whichever fake was installed last; here two runs at once each list through
/// their own, every time.
#[test]
fn two_runs_at_once_each_drive_their_own_suite() {
    let listed_by = |suite: batten::mutate::schema::RunSuite| {
        (0..200)
            .map(|_| {
                batten::mutate::list_mutants(&suite, Path::new("."), Path::new("no-runner"), None)
                    .expect_err("the fake answers every listing with its name")
                    .to_string()
            })
            .collect::<std::collections::BTreeSet<String>>()
    };
    let (first, second) = batten_ambient::thread::both(
        || listed_by(batten::mutate::schema::RunSuite::fake(Named("first"))),
        || listed_by(batten::mutate::schema::RunSuite::fake(Named("second"))),
    );
    assert_eq!(
        first,
        std::collections::BTreeSet::from([String::from("first")])
    );
    assert_eq!(
        second,
        std::collections::BTreeSet::from([String::from("second")])
    );
}
