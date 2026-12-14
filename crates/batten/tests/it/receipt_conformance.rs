//! The receipt design's conformance cases (CLOUD-3043), run as data.
//!
//! `crates/batten/tests/conformance/cases.toml` holds one row per row of every
//! case table of "Receipt design: conformance cases", and is the authority
//! from the commit that adds it. A row that cannot pass yet names the tracker
//! row that owes it (`owed_by`) and the one counter or behaviour it is owed for
//! (`owed_for`). Such a row must fail, and on exactly that: a row that passes
//! while owed is red, and so is one that fails on anything else, so a missing
//! measurement cannot hide behind an owed mark.
//!
//! The harness measures what it can itself. `ran` is a ledger every synthetic
//! unit appends its identity to when it executes; `procs_left` is the live
//! processes carrying the case's marker in their environment, wherever they
//! went; I1 re-executes every unit the lap did not run, straight from the
//! fixture, and compares verdicts. Counters only the engine can know are read
//! from one line a step prints, `step counters <name>=<n> …`, and a counter the
//! line lacks is that counter's failure. No case sleeps.
//!
//! # Inventory (CLOUD-2904)
//!
//! Every `cases.toml` row stays judged; tests, not rows, are what consolidate.
//! The rows group by the mechanism their lap needs, which bounds what one test
//! can share:
//!
//! - **Plain lap** (about 70 rows: A0, A4–A5, A7, A9, A12, B*, C*, D*, E6–E10,
//!   G6–G9, R1–R2, T7, V1–V2): one fixture, laps in process
//!   ([`lap_in_process`]); rows over one fixture's history chain in one test.
//! - **Held at a stop point** (about 25 rows: A0b, A6, A6b, A8, A10, P6–P9,
//!   P11, T1, T6, T8, X1–X7, X10–X11, X14, R4): a lap process held on FIFOs
//!   and killed or released. `// PROCESS-BOUNDARY`: the subject is a stopped
//!   process; one case per stop behaviour.
//! - **Wired** (about 40 rows: A1–A3, A3b, A11, D14, E1–E5, F1–F5, P1–P5,
//!   P8b, P10, R3, T2–T5, X12–X13, X15): a container wired to a state host,
//!   its store's refs read for `pushed` and `record_listings`.
//! - **Scale and clones** (A2–A3, D3–D4, D12, F4–F5, E11): partial clones and
//!   scaled unit sets beside a full clone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Output;

use batten::capture::Streamed as _;

use crate::common::{self, stderr, stdout};

/// The cases file, read from the tree the suite was built from.
const CASES: &str = include_str!("../conformance/cases.toml");

/// The counters the engine alone can report, read from its `step counters`
/// line: every case asserting one starts owed for it.
const ENGINE_COUNTERS: [&str; 10] = [
    "minted",
    "pushed",
    "unpushed",
    "keys",
    "diffs",
    "diff_base",
    "records",
    "record_listings",
    "commits_visited",
    "pruned",
];

/// The counters the harness measures itself.
const HARNESS_COUNTERS: [&str; 10] = [
    "ran",
    "started",
    "wrapped",
    "excess",
    "compiles",
    "rpc",
    "bytes_read",
    "bytes_written",
    "procs_left",
    "manual",
];

/// The environment variable a lap and every process it starts carries, naming
/// the case: what `procs_left` counts by.
pub(crate) const MARK: &str = "BATTEN_CONFORMANCE_LAP";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Cases {
    invariant: Vec<Invariant>,
    point: Vec<Point>,
    case: Vec<Case>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Invariant {
    id: String,
    #[expect(
        dead_code,
        reason = "read by a reader of the file, checked present by serde"
    )]
    statement: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    id: String,
    #[expect(
        dead_code,
        reason = "read by a reader of the file, checked present by serde"
    )]
    r#where: String,
}

#[derive(serde::Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    section: String,
    #[serde(default)]
    real: bool,
    /// The scenario a `real` case's lap is, checked against the one its
    /// fixture's lap prints (CLOUD-3123).
    scenario: Option<String>,
    /// Whether a `real` case's lap resumes a killed run (CLOUD-3123).
    #[serde(default)]
    killed: bool,
    #[serde(default)]
    kinds: Vec<String>,
    given: String,
    expect: String,
    owed_by: Option<String>,
    owed_for: Option<String>,
}

fn cases() -> Cases {
    toml::from_str(CASES).expect("cases.toml parses")
}

/// What one run of a case measured: each counter it could read, by name. A
/// counter absent here was not measured, which is a failure of that counter.
#[derive(Default, Debug)]
struct Outcome {
    counters: BTreeMap<String, String>,
    /// The behaviours the case checked and found wrong, by name.
    broken: BTreeSet<String>,
}

/// Why a case failed: every counter it asserted that was unmeasured or wrong,
/// and every behaviour found broken.
fn failures(case: &Case, outcome: &Outcome) -> BTreeSet<String> {
    let mut failed: BTreeSet<String> = asserted(case)
        .into_iter()
        .filter(|name| !outcome.counters.contains_key(name))
        .collect();
    // `pushed` IS READ FROM A STORE: a case that asserts it and measured none
    // ran with no store, so nothing it could say about the store was
    // measured. That is an unbuilt scenario, never a counter an owed line
    // covers.
    // A REAL CASE'S TYPED SCENARIO IS THE ONE ITS LAP PRINTS (CLOUD-3123), so
    // no case is classified by hand unchecked. A case not real types none.
    if case.real && outcome.counters.get(LAP_SCENARIO) != case.scenario.as_ref() {
        failed.insert(String::from("typed_scenario"));
    }
    if failed.contains("pushed") {
        failed.insert(String::from("scenario"));
    }
    // A STATED VALUE IS COMPARED, NOT ONLY MEASURED: `ran=0` in `expect` with
    // `ran=2` measured fails on `ran`. Measured-and-wrong was a pass before.
    for (name, want) in stated(case) {
        if outcome
            .counters
            .get(&name)
            .is_some_and(|measured| *measured != want)
        {
            failed.insert(name);
        }
    }
    failed.extend(outcome.broken.iter().cloned());
    failed
}

/// Every `name=N` a case's expectation states, N a plain number.
///
/// THE FIRST STATEMENT OF A NAME IS THE MEASURED LAP'S (B9b): an expectation
/// that walks on, "`ran=0`; then `x` changes: `ran=1`", states its later
/// phase for the case to check itself, and comparing both values against one
/// lap made it unpassable.
fn stated(case: &Case) -> Vec<(String, String)> {
    let mut seen = BTreeSet::new();
    case.expect
        .split('`')
        .skip(1)
        .step_by(2)
        .flat_map(str::split_whitespace)
        .filter_map(|code| {
            let (name, value) = code.split_once('=')?;
            let value = value.trim_end_matches([',', ';', '.']);
            (asserted_name(name) && !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
                .then(|| (name.to_owned(), value.to_owned()))
        })
        .filter(|(name, _)| seen.insert(name.clone()))
        .collect()
}

/// Whether `name` is a counter the harness or the engine reports.
fn asserted_name(name: &str) -> bool {
    ENGINE_COUNTERS.contains(&name) || HARNESS_COUNTERS.contains(&name)
}

/// The counters a case's expectation names, in the document's own spelling.
fn asserted(case: &Case) -> BTreeSet<String> {
    case.expect
        .split('`')
        .skip(1)
        .step_by(2)
        .flat_map(str::split_whitespace)
        .filter_map(|code| {
            let name: String = code
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                .collect();
            (ENGINE_COUNTERS.contains(&name.as_str()) || HARNESS_COUNTERS.contains(&name.as_str()))
                .then_some(name)
        })
        .collect()
}

/// The judgement on one case: `Ok` when it passes unowed, or fails on exactly
/// what it is owed for; `Err` with the reason otherwise.
fn judge(case: &Case, outcome: &Outcome) -> Result<(), String> {
    let failed = failures(case, outcome);
    match (&case.owed_by, &case.owed_for) {
        (None, None) if failed.is_empty() => Ok(()),
        (None, None) => Err(format!("{} failed on {failed:?}", case.id)),
        (Some(by), Some(owed)) => {
            if failed.is_empty() {
                return Err(format!(
                    "{} passes while owed by {by} for `{owed}`: earn it by deleting its owed lines",
                    case.id
                ));
            }
            let other: BTreeSet<&String> = failed.iter().filter(|name| *name != owed).collect();
            if !failed.contains(owed) {
                return Err(format!(
                    "{} is owed for `{owed}` but `{owed}` did not fail; it failed on {failed:?}",
                    case.id
                ));
            }
            if !other.is_empty() {
                return Err(format!(
                    "{} is owed for `{owed}` but also failed on {other:?}",
                    case.id
                ));
            }
            Ok(())
        }
        _ => Err(format!(
            "{} carries one of `owed_by` and `owed_for` without the other",
            case.id
        )),
    }
}

/// The engine's counters for one lap: every `step counters` line's pairs,
/// a number SUMMED across the lap's steps (each step prints its own), any
/// other value the last one printed.
/// Whether a `step counters` line's rest is the lap's closing sum.
fn closing_line(rest: &str) -> bool {
    let names: Vec<&str> = rest
        .split_whitespace()
        .filter_map(|pair| pair.split_once('=').map(|(name, _)| name))
        .collect();
    names == ["diffs", "keys", "records"]
}

/// The counter a lap's printed scenario is kept under (CLOUD-3123): its
/// LAST lap's, as a case judges its last lap.
const LAP_SCENARIO: &str = "lap_scenario";

fn engine_counters(out: &Output) -> BTreeMap<String, String> {
    let mut counters: BTreeMap<String, String> = BTreeMap::new();
    if let Some(scenario) = stderr(out)
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("land: scenario "))
    {
        counters.insert(LAP_SCENARIO.to_owned(), scenario.trim().to_owned());
    }
    // THE LAP'S CLOSING LINE IS NOT READ (`lap_counts::say`): exactly
    // `diffs keys records`, it repeats what the step lines already said, and
    // summed with them it counted twice (A6b: one record written, 2 read).
    for (name, value) in format!("{}{}", stdout(out), stderr(out))
        .lines()
        .filter_map(|line| line.trim().strip_prefix("step counters "))
        .filter(|rest| !closing_line(rest))
        .flat_map(|rest| {
            rest.split_whitespace()
                .filter_map(|pair| pair.split_once('='))
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect::<Vec<_>>()
        })
    {
        // `unpushed` IS A LEVEL, NOT A DELTA (`receipts::pushed_line`): every
        // process prints the receipts still unexported when it ends, so the
        // last line is the lap's, and summing them counted one wait per
        // printer (T4: 2 receipts unpushed read as 7).
        if name == "unpushed" {
            counters.insert(name, value);
            continue;
        }
        let summed = value.parse::<u64>().ok().map(|add| {
            counters
                .get(&name)
                .and_then(|held| held.parse::<u64>().ok())
                .unwrap_or(0)
                + add
        });
        counters.insert(name, summed.map_or(value, |sum| sum.to_string()));
    }
    // A COUNTER NO STEP LINE NAMED is the closing line's: a lap whose steps
    // printed no `records` still says `records=0` there (A9).
    if let Some(rest) = stdout(out)
        .lines()
        .rev()
        .filter_map(|line| line.trim().strip_prefix("step counters "))
        .find(|rest| closing_line(rest))
    {
        for (name, value) in rest
            .split_whitespace()
            .filter_map(|pair| pair.split_once('='))
        {
            counters
                .entry(name.to_owned())
                .or_insert_with(|| value.to_owned());
        }
    }
    counters
}

// --- the fixture ---------------------------------------------------------

/// A synthetic unit: one file it reads, the step that runs it, and the steps
/// it runs after.
struct Unit {
    step: &'static str,
    file: &'static str,
    after: &'static [&'static str],
}

/// The fixture's units: two whole-file units in steps of their own.
const UNITS: [Unit; 2] = [
    Unit {
        step: "f-a",
        file: "a.txt",
        after: &[],
    },
    Unit {
        step: "f-b",
        file: "b.txt",
        // AFTER `f-a`, so a lap held at `f-b` has always finished `f-a`: the
        // stop cases need a finished unit beside a held one, never a race.
        after: &["f-a"],
    },
];

/// One `[[step]]` row of group `lap` for `unit`: one argv, no shell. The row
/// runs [`unit_exe`], its step, file and ledger in its argv.
fn unit_row(unit: &Unit, ledger: &Path) -> String {
    let argv = [
        unit_exe().display().to_string(),
        format!("step={}", unit.step),
        format!("unit={}", unit.file),
        format!("{LEDGER_FILTER}{}", ledger.display()),
        // A MARKER [`scale_into`] inserts its `file=` argument before.
        String::from("--exact"),
    ];
    // THE HOLDS REACH THE UNIT UNKEYED (C6b): a unit runs with its declared
    // variables alone, so undeclared the `CONFORMANCE_*` hold never fired and
    // A6b's test waited forever on a report no unit wrote. The default
    // patterns stay keyed as they were.
    format!(
        "[[step]]\nid = \"{}\"\ngroup = \"lap\"\nrun = [{}]\n\
         inputs = [\"{}\"]\ntools = [[\"batten\", \"step\", \"config\", \"--\", \"version\"], \
         [\"batten\", \"step\", \"env\", \"--exclude\", \"CONFORMANCE_HOLD\", \
         \"--exclude\", \"CONFORMANCE_HOLD_AFTER\", \"--exclude\", \"CONFORMANCE_HOLD_UNIT\", \
         \"--exclude\", \"CONFORMANCE_REPORT\", \"--exclude\", \"CONFORMANCE_GO\", \
         \"--exclude\", \"HOME\", \"--\", \
         \"RUST*\", \"CARGO_*\", \"CI\", \"HOME\", \"CONFORMANCE_HOLD\", \
         \"CONFORMANCE_HOLD_AFTER\", \"CONFORMANCE_HOLD_UNIT\", \"CONFORMANCE_REPORT\", \
         \"CONFORMANCE_GO\"]]\n\
         depends_on = [{}]\n\n",
        unit.step,
        argv.iter()
            .map(|arg| format!("{arg:?}"))
            .collect::<Vec<_>>()
            .join(", "),
        input_of(unit.file),
        unit.after
            .iter()
            .map(|step| format!("\"{step}\""))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// The input a unit's row declares for its `file`: a listed directory is every
/// path under it, a probed path is that path, a read file is itself.
fn input_of(file: &str) -> String {
    if let Some(listed) = file.strip_suffix('/') {
        format!("{listed}/**")
    } else if file.starts_with('$') {
        UNITS[0].file.to_owned()
    } else if file.starts_with('@') || file.starts_with('^') {
        // A POINTING UNIT reads whatever its pointer names, and a TURNING
        // unit either of two files, so each row declares every text file.
        String::from("*.txt")
    } else {
        file.trim_start_matches('?').to_owned()
    }
}

/// The argument that carries a unit's ledger path in [`unit_row`]'s argv.
const LEDGER_FILTER: &str = "ledger=";

/// The argument that names the file a scaled row's unit reads in place
/// of its program's own ([`scale_into`]): 77 rows share `f-a`'s program and
/// each must read the one file it declares.
const FILE_FILTER: &str = "file=";

/// What a fixture unit does when its row runs it: held before it starts when
/// `CONFORMANCE_HOLD` names it, then its identity appended to the ledger, then
/// its file read (a read that fails is the unit's red), then held again when
/// `CONFORMANCE_HOLD_AFTER` names it. A hold reports this process's id to
/// `CONFORMANCE_REPORT` and waits for a line on the `CONFORMANCE_GO` FIFO.
/// The program's source. Its argv carries the unit: `step=<id>`,
/// `unit=<file>`, [`LEDGER_FILTER`] and, on a scaled row, [`FILE_FILTER`].
/// A failed read panics, which is the unit's red.
fn unit_source() -> String {
    format!(
        r#"use std::io::{{BufRead as _, Write as _}};
fn arg(prefix: &str) -> Option<String> {{
    std::env::args().find_map(|arg| arg.strip_prefix(prefix).map(str::to_owned))
}}
fn main() {{
    let step = arg("step=").expect("the row names its step");
    let file = arg("unit=").expect("the row names its unit's file");
    let ledger = std::path::PathBuf::from(arg({ledger:?}).expect("the row names its ledger"));
    let hold = |var: &str| {{
        if std::env::var(var).ok().as_deref() != Some(step.as_str()) {{
            return;
        }}
        let report = std::env::var_os("CONFORMANCE_REPORT").expect("a hold's report path");
        std::fs::write(report, format!("{{}}\n", std::process::id())).expect("report the hold");
        let go = std::env::var_os("CONFORMANCE_GO").expect("a hold's FIFO");
        let mut line = String::new();
        std::io::BufReader::new(std::fs::File::open(go).expect("open the FIFO"))
            .read_line(&mut line)
            .expect("wait on the FIFO");
    }};
    hold("CONFORMANCE_HOLD");
    writeln!(
        std::fs::OpenOptions::new().create(true).append(true).open(&ledger).expect("open the ledger"),
        "{{step}}"
    )
    .expect("append to the ledger");
    if let Some(listed) = file.strip_suffix('/') {{
        let _ = std::fs::read_dir(listed).expect("the unit lists its directory").count();
    }} else if let Some(read) = file.strip_prefix('%') {{
        std::fs::read(read).expect("the unit reads its file");
        assert!(
            !ledger.with_file_name({flaky:?}).exists(),
            "the flaky unit fails while its sentinel stands"
        );
    }} else if let Some(variable) = file.strip_prefix('$') {{
        assert!(
            std::env::var_os(variable).is_some(),
            "the unit depends on {{variable}}, which its row never declared"
        );
        std::fs::read({first:?}).expect("the unit reads its file");
    }} else if let Some(pointer) = file.strip_prefix('@') {{
        let named = std::fs::read_to_string(pointer).expect("the unit reads its pointer");
        std::fs::read(named.trim()).expect("the unit reads the file its pointer names");
    }} else if let Some(pair) = file.strip_prefix('^') {{
        let (first, second) = pair.split_once('|').expect("two files");
        let turned = ledger.with_file_name({turn:?}).exists();
        std::fs::read(if turned {{ second }} else {{ first }}).expect("the unit reads its file");
    }} else if let Some(probed) = file.strip_prefix('?') {{
        let _ = std::fs::metadata(probed).is_ok();
    }} else {{
        let read = arg({file_filter:?}).unwrap_or_else(|| file.clone());
        std::fs::read(read).expect("the unit reads its file");
        if step == {compiling:?} {{
            std::fs::read(".cargo/config.toml").expect("the unit reads its build configuration");
        }}
    }}
    hold("CONFORMANCE_HOLD_AFTER");
}}
"#,
        ledger = LEDGER_FILTER,
        flaky = FLAKY_SENTINEL,
        first = UNITS[0].file,
        turn = TURN_SENTINEL,
        file_filter = FILE_FILTER,
        compiling = COMPILING.step,
    )
}

/// [`unit_source`] compiled, once per source: kept beside the scratch parent
/// as F4's seed is, named by a digest of the source, written to a unique path
/// and renamed into place. A STANDALONE PROGRAM, NOT THIS TEST BINARY: a unit
/// runs under the lap's tracer, and loading the whole suite there cost ~0.5 s
/// a unit, which D13's hundred laps and F2's 79 steps paid in full.
fn unit_exe() -> PathBuf {
    static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    EXE.get_or_init(|| {
        use std::hash::{Hash as _, Hasher as _};
        let source = unit_source();
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut digest);
        let root = common::scratch_parent()
            .parent()
            .expect("the target directory")
            .join("conformance-unit");
        std::fs::create_dir_all(&root).expect("the unit's directory");
        let exe = root.join(format!("unit-{:016x}", digest.finish()));
        if !exe.is_file() {
            let building = root.join(format!("building-{}", std::process::id()));
            std::fs::create_dir_all(&building).expect("the build's directory");
            let built = compiled(&building, "unit", &source);
            std::fs::rename(&built, &exe).expect("publish the unit program");
            std::fs::remove_dir_all(&building).unwrap_or_default();
        }
        exe
    })
    .clone()
}

/// A unit the fixture does not start with: B16 adds it, its file and its row
/// in one commit.
const LATE_UNIT: Unit = Unit {
    step: "f-c",
    file: "c.txt",
    after: &[],
};

/// A unit that lists directory `k`: B4 adds it.
const LISTER: Unit = Unit {
    step: "f-l",
    file: "k/",
    after: &[],
};

/// A unit that reads `ptr.txt`, then the file `ptr.txt` names: B14 adds it.
const POINTER: Unit = Unit {
    step: "f-r",
    file: "@ptr.txt",
    after: &[],
};

/// A unit that reads `CONFORMANCE_UNDECLARED`, which its row never declares:
/// C6b adds it.
const ENV_READER: Unit = Unit {
    step: "f-e",
    file: "$CONFORMANCE_UNDECLARED",
    after: &[],
};

/// A unit that reads `ignored.txt`, a path the fixture's `.gitignore` names:
/// A11 adds it.
const IGNORED: Unit = Unit {
    step: "f-i",
    file: "ignored.txt",
    after: &[],
};

/// The file whose presence beside the ledger turns [`TURNER`] to `b.txt`.
const TURN_SENTINEL: &str = "turned";

/// A unit that reads `a.txt`, or `b.txt` once turned: A10 adds it.
#[cfg(target_os = "linux")]
const TURNER: Unit = Unit {
    step: "f-t",
    file: "^a.txt|b.txt",
    after: &[],
};

/// The file whose presence beside the ledger turns [`FLAKY`] red.
const FLAKY_SENTINEL: &str = "flaky-fails";

/// A unit whose verdict flips with [`FLAKY_SENTINEL`] while its key holds:
/// A7 and P5 add it.
const FLAKY: Unit = Unit {
    step: "f-x",
    file: "%x.txt",
    after: &[],
};

/// A unit that probes `maybe.txt`, absent when it first runs: B5 adds it.
const PROBE: Unit = Unit {
    step: "f-p",
    file: "?maybe.txt",
    after: &[],
};

/// C7's unit that COMPILES: it reads the lockfile and the build configuration
/// and names the compiler as a tool, where [`UNITS`] read text and run none.
const COMPILING: Unit = Unit {
    step: "f-d",
    file: "Cargo.lock",
    after: &[],
};

/// C7: a lockfile, a build configuration and a compiler version change, each
/// in turn, reaches every unit that compiles ([`COMPILING`]) and no other.
fn case_c7(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    common::write(&dir, "Cargo.lock", "version = 4\n");
    common::write(&dir, ".cargo/config.toml", "[build]\n");
    let row = unit_row(&COMPILING, &ledger)
        .replace(
            "inputs = [\"Cargo.lock\"]",
            "inputs = [\"Cargo.lock\", \".cargo/config.toml\"]",
        )
        // The first tool by prefix: the env tool after it stays (C6b).
        .replace(
            "tools = [[\"batten\", \"step\", \"config\", \"--\", \"version\"]",
            "tools = [[\"rustc\", \"-vV\"]",
        );
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(&dir, "batten.toml", &format!("{config}{row}"));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let changed = |label: &str, out: Output, from: usize| {
        assert!(out.status.success(), "{label}: {}", stderr(&out));
        (label.to_owned(), ran(&ledger, from))
    };
    let from = ran(&ledger, 0).len();
    commit_file(&dir, "Cargo.lock", "version = 4\n# changed\n");
    let lock = changed("lockfile", lap(&dir, &case.id), from);
    let from = ran(&ledger, 0).len();
    commit_file(&dir, ".cargo/config.toml", "[build]\nincremental = true\n");
    let build = changed("build", lap(&dir, &case.id), from);
    // ANOTHER COMPILER: a `rustc` first on PATH whose `-vV` names a version
    // no toolchain has; the lap runs nothing that would invoke it otherwise.
    // AT A NEW COMMIT, as a toolchain change arrives (its pin moves): at an
    // unchanged head the step record answers its commit without re-reading
    // a row's tool lines (00ba69fdc), so the commit is what the per-unit key,
    // and its tool line, is asked at. No unit reads the committed file.
    commit_file(&dir, "toolchain.pin", "0.0.0-c7\n");
    let shim = compiled(
        &root,
        "rustc",
        "fn main() { println!(\"rustc 0.0.0-c7\\nhost: c7-host\"); }",
    );
    let from = ran(&ledger, 0).len();
    let compiler = changed("compiler", lap_with(&dir, &case.id, shim.parent()), from);
    let mut outcome = measured(&[]);
    for (label, units) in [lock, build, compiler] {
        outcome
            .counters
            .insert(format!("ran_{label}"), units.join(","));
        if units != ["f-d"] {
            outcome.broken.insert(String::from("behaviour"));
        }
    }
    outcome
}

/// B10: `f-b` last recorded three commits back while `f-a` recorded at every
/// commit since. `b.txt` changed in the first of those commits, `a.txt` in the
/// two after. Keyed from ITS OWN record, `f-b` reaches its change and runs;
/// keyed from the newest record any step left, it would answer a stale hit.
fn case_b10(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "b.txt", "b, changed while f-b sat out\n");
    for n in 0..3 {
        if n > 0 {
            commit_file(&dir, "a.txt", &format!("a, change {n}\n"));
        }
        let alone = crate::receipt_conformance_traced::step_alone(&dir, &case.id, "f-a");
        assert!(alone.status.success(), "f-a alone: {}", stderr(&alone));
    }
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    let ran_now = ran(&ledger, from);
    outcome
        .counters
        .insert(String::from("ran_units"), ran_now.join(","));
    // PER STEP, keys = |reach(own record..HEAD)|: `f-a`'s own record is HEAD
    // (0), `f-b`'s reaches `b.txt` (1). Each step prints its own keyed line
    // (`diff_base=record keys=N`), in the graph's order; the lap's `keys`
    // counter is their sum, which is not what the case states.
    let per_step: Vec<String> = stderr(&out)
        .lines()
        .filter(|line| line.contains("diff_base=record"))
        .filter_map(|line| {
            line.split_whitespace()
                .find_map(|word| word.strip_prefix("keys="))
        })
        .map(str::to_owned)
        .collect();
    outcome
        .counters
        .insert(String::from("keys_per_step"), per_step.join(","));
    if !out.status.success() || ran_now != ["f-b"] || per_step != ["0", "1"] {
        outcome.broken.insert(String::from("keys"));
    }
    outcome
}

/// A fixture repository with [`UNITS`], its ledger beside the repository.
fn fixture(name: &str) -> (PathBuf, PathBuf) {
    let root = common::scratch(&format!("receipt-conformance-{name}"));
    let dir = root.join("repo");
    let ledger = root.join("ledger");
    common::init_repo(&dir);
    common::git_in(&dir, &["checkout", "-qB", "main"]);
    units_into(&dir, &ledger);
    (dir, ledger)
}

/// [`UNITS`]' files and rows written into the repository at `dir` and
/// committed, each row appending to `ledger`.
fn units_into(dir: &Path, ledger: &Path) {
    for unit in &UNITS {
        common::write(dir, unit.file, &format!("{}\n", unit.file));
    }
    let rows: String = UNITS.iter().map(|unit| unit_row(unit, ledger)).collect();
    common::write(dir, "batten.toml", &format!("version = 1\n\n{rows}"));
    common::git_in(dir, &["add", "-A"]);
    common::git_in(dir, &["commit", "-qm", "the conformance units"]);
}

/// `ran`: the units the ledger says executed, counted from `from` lines on.
fn ran(ledger: &Path, from: usize) -> Vec<String> {
    std::fs::read_to_string(ledger)
        .unwrap_or_default()
        .lines()
        .skip(from)
        .map(str::to_owned)
        .collect()
}

/// One lap over the fixture's `lap` group, marked with `case`.
fn lap(dir: &Path, case: &str) -> Output {
    lap_with(dir, case, None)
}

/// [`lap`] with `first` ahead of everything on `PATH`: a shim the harness
/// counts through, such as [`rustc_shim`]'s.
fn lap_with(dir: &Path, case: &str, first: Option<&Path>) -> Output {
    lap_env(dir, case, first, &[])
}

/// [`lap_with`] with `vars` set in the lap's environment.
fn lap_env(dir: &Path, case: &str, first: Option<&Path>, vars: &[(&str, &str)]) -> Output {
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        first
            .map(Path::to_path_buf)
            .into_iter()
            .chain(std::iter::once(bin))
            .chain(std::env::split_paths(&inherited)),
    )
    .expect("join PATH");
    let mut command = common::batten();
    command
        .args(["land", "verify"])
        .env("PATH", path)
        .env(MARK, case)
        .env(
            "LAND_VERIFY",
            format!("{} step graph run lap", common::batten_exe()),
        )
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .envs(vars.iter().copied())
        .current_dir(dir);
    command.streamed_output().expect("run the lap")
}

/// `batten <args>` in `dir` as a container wired to `host`'s state
/// repository, with its own state directory: a lap's `land verify` over the
/// `lap` group, or a `receipt` verb.
fn lap_wired(
    dir: &Path,
    case: &str,
    wiring: (&crate::common::state_host::Host, &Path),
    args: &[&str],
) -> Output {
    lap_wired_env(dir, case, wiring, args, &[])
}

/// [`lap_wired`] with `envs` set on the command as well.
fn lap_wired_env(
    dir: &Path,
    case: &str,
    wiring: (&crate::common::state_host::Host, &Path),
    args: &[&str],
    envs: &[(&str, &str)],
) -> Output {
    lap_wired_command(dir, case, wiring, args, envs)
        .streamed_output()
        .expect("run batten")
}

/// [`lap_wired_env`]'s command, not yet run, so a case can spawn and hold it.
pub(crate) fn lap_wired_command(
    dir: &Path,
    case: &str,
    (host, state): (&crate::common::state_host::Host, &Path),
    args: &[&str],
    envs: &[(&str, &str)],
) -> common::Batten {
    use crate::common::StateHome as _;
    // A CALLER'S `LAND_VERIFY` WINS (X15): the local kinds wrap the lap's
    // command (`prlimit`, a mount namespace) and keep the rest of the wiring.
    let verify = envs
        .iter()
        .find(|(name, _)| *name == "LAND_VERIFY")
        .map_or_else(
            || format!("{} step graph run lap", common::batten_exe()),
            |(_, value)| (*value).to_owned(),
        );
    // THE BINARY UNDER TEST RUNS THE STEPS TOO (X15): without its directory
    // first on `PATH`, a step child is whatever `batten` the host installed,
    // a release build in which no stop or fail point exists.
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&inherited)))
        .expect("join PATH");
    let mut command = common::batten();
    // A CALLER'S `PATH` WINS (A1): one that puts a counting shim first already
    // names the binary's directory, and must not be replaced by this one.
    command
        .env("PATH", path)
        .envs(envs.iter().copied())
        .args(args)
        .env(MARK, case)
        .env("LAND_VERIFY", verify)
        .env(
            batten::session::STATE_REPO_ENV,
            crate::receipt_publish::STATE_PATH,
        )
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .current_dir(dir);
    command.state_dir(state);
    command
}

/// Each stage's verdict as the lap reported it: `ran` or `hit`.
fn stage_verdicts(out: &Output) -> BTreeMap<String, String> {
    format!("{}{}", stdout(out), stderr(out))
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next()? == "stage").then_some(())?;
            let (id, verdict) = (words.next()?, words.next()?);
            matches!(verdict, "ran" | "hit").then(|| (id.to_owned(), verdict.to_owned()))
        })
        .collect()
}

/// `procs_left`: live processes whose environment carries `MARK=case`. Off
/// Linux there is no `/proc` to read and the count is 0, which is why each
/// case that counts states its off-Linux contract with `cfg!` and returns.
fn procs_left(case: &str) -> usize {
    marked_pids(case).len()
}

/// The pids of live processes whose environment carries `MARK=case`.
fn marked_pids(case: &str) -> Vec<i32> {
    let needle = format!("{MARK}={case}");
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter(|entry| {
            std::fs::read(entry.path().join("environ")).is_ok_and(|environ| {
                environ
                    .split(|byte| *byte == 0)
                    .any(|var| var == needle.as_bytes())
            })
        })
        .filter_map(|entry| entry.file_name().to_string_lossy().parse().ok())
        .collect()
}

/// SIGKILL every process marked `case`, the whole stopped run: a pass per
/// generation a process could spawn between scans, bounded by a count.
#[cfg(unix)]
fn kill_marked(case: &str) {
    for _ in 0..8 {
        let pids = marked_pids(case);
        if pids.is_empty() {
            return;
        }
        for pid in pids {
            if let Some(pid) = rustix::process::Pid::from_raw(pid) {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
        }
    }
}

/// [`kill_marked`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn kill_marked(_: &str) {
    unreachable!("kill_marked holds a unix process boundary")
}

/// A watch on a held unit's pid that a reused pid cannot fool: a pidfd on
/// Linux. Off Linux there is no pidfd; the cases that watch return first.
#[cfg(target_os = "linux")]
type Watch = std::os::fd::OwnedFd;
#[cfg(not(target_os = "linux"))]
struct Watch;

#[cfg(target_os = "linux")]
fn watch(pid: &str) -> Watch {
    rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit")
}

#[cfg(not(target_os = "linux"))]
fn watch(_pid: &str) -> Watch {
    Watch
}

/// Blocks until the watched process is gone, a zombie included.
#[cfg(target_os = "linux")]
fn await_gone(watched: &Watch) {
    common::await_gone_fd(watched);
}

#[cfg(not(target_os = "linux"))]
fn await_gone(_watched: &Watch) {}

/// `command`, started in a process group of its own, so the child leaves the
/// test's group. Off Linux the command is returned as it is.
#[cfg(target_os = "linux")]
#[expect(
    clippy::disallowed_types,
    reason = "stays: it spawns nothing, it only sets the process group on a command its caller spawns"
)]
fn detached(command: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0)
}

#[cfg(not(target_os = "linux"))]
#[expect(
    clippy::disallowed_types,
    reason = "stays: it spawns nothing, it returns its caller's command unchanged"
)]
fn detached(command: &mut std::process::Command) -> &mut std::process::Command {
    command
}

/// I1, sound: every unit the lap did not run is re-executed straight from the
/// fixture, with no receipt, and must give the verdict the lap reported for it.
/// The harness asks the engine nothing. `Err` names each disagreement.
#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: re-executing a fixture unit outside the engine is the point, so the harness asks the engine nothing"
)]
fn sound(dir: &Path, lap_green: bool, not_run: &[&Unit]) -> Result<(), Vec<String>> {
    let disagree: Vec<String> = not_run
        .iter()
        .filter_map(|unit| {
            let passed = std::process::Command::new("cat")
                .arg(dir.join(unit.file))
                .stdout(std::process::Stdio::null())
                .status()
                .expect("re-execute the unit")
                .success();
            (passed != lap_green)
                .then(|| format!("{} re-executes {passed}, lap said {lap_green}", unit.step))
        })
        .collect();
    if disagree.is_empty() {
        Ok(())
    } else {
        Err(disagree)
    }
}

// --- the file ------------------------------------------------------------

/// The file holds every case table's rows once, each owed both ways or
/// neither, every owed counter one the case asserts or `behaviour`, and the
/// ten invariants and twenty-eight stop points the cases name.
///
/// Fails by: a row dropped or duplicated, an owed mark naming a counter its
/// case never asserts (an owed row that can never fail on it), or a missing
/// stop point the stop matrix is generated from.
#[test]
fn every_case_table_row_is_one_row_owed_for_what_it_asserts() {
    let cases = cases();
    let ids: BTreeSet<&str> = cases.case.iter().map(|case| case.id.as_str()).collect();
    assert_eq!(ids.len(), cases.case.len(), "a case id is duplicated");
    assert_eq!(
        cases.case.len(),
        152,
        "the document's case tables hold 152 rows (N1-N4 added, CLOUD-2904)"
    );
    let invariants: Vec<&str> = cases.invariant.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        invariants,
        (1..=10).map(|n| format!("I{n}")).collect::<Vec<_>>()
    );
    let points: BTreeSet<&str> = cases.point.iter().map(|row| row.id.as_str()).collect();
    for n in 0..=26 {
        assert!(points.contains(format!("K{n}").as_str()), "stop point K{n}");
    }
    let real: BTreeSet<&str> = cases
        .case
        .iter()
        .filter(|case| case.real)
        .map(|case| case.id.as_str())
        .collect();
    assert_eq!(
        real,
        [
            "A1", "A2", "A3", "A6", "A6b", "B1", "B2", "B19", "B22", "C9", "D3", "E1", "E2", "F5"
        ]
        .into(),
        "the fourteen rows marked real (A6, A6b, B22: CLOUD-3123)"
    );
    for case in &cases.case {
        assert!(
            !case.section.is_empty() && !case.given.is_empty(),
            "{} is whole",
            case.id
        );
        assert!(
            case.kinds
                .iter()
                .all(|kind| "FTMCPWGXE".contains(kind.as_str()) && kind.len() == 1),
            "{} names a unit kind the document defines",
            case.id
        );
        match (&case.owed_by, &case.owed_for) {
            (Some(by), Some(owed)) => {
                assert!(
                    by.starts_with("CLOUD-"),
                    "{} is owed by a tracker row",
                    case.id
                );
                assert!(
                    owed == "behaviour" || asserted(case).contains(owed),
                    "{} is owed for `{owed}`, which its expectation does not assert",
                    case.id
                );
            }
            (None, None) => {}
            _ => panic!("{} carries one owed line without the other", case.id),
        }
    }
}

/// Run `id`'s case alone and judge it: it holds, or fails on exactly what
/// it is owed for.
///
/// A SCENARIO THAT PANICS IS A FAILURE OF THAT CASE, recorded as broken on
/// `panicked`, so the judge still names what it is owed for rather than the
/// panic standing in for a verdict. A case with no scenario built measured
/// nothing, a failure of its own (`scenario`) that no owed mark covers.
pub(crate) fn judge_one(id: &str) {
    judge_run(id, scenario);
}

/// Judge case `id` on what `run` measures: the whole case, or a part of it.
fn judge_run(id: &str, run: impl Fn(&Case) -> Outcome) {
    let cases = cases();
    let case = cases
        .case
        .iter()
        .find(|case| case.id == id)
        .unwrap_or_else(|| panic!("{id} is a case in cases.toml"));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(case)))
        .unwrap_or_else(|_| Outcome {
            counters: BTreeMap::new(),
            broken: [String::from("panicked")].into(),
        });
    let verdict = judge(case, &outcome);
    if UNBUILT.contains(&id) {
        assert!(
            verdict.is_err(),
            "{id} holds now: earn it by removing it from `UNBUILT` — measured {:?}",
            outcome.counters
        );
    } else if let Err(why) = verdict {
        panic!("{why} — measured {:?}", outcome.counters);
    }
}

/// Every case in `cases.toml` is a `cases!` row or listed in `UNBUILT`, and
/// no row or listing names a case the document does not hold. A case may be
/// both: built, and not holding yet.
///
/// Fails by: a case added to the document with no test, or a test whose case
/// was deleted.
#[test]
fn every_case_is_built_or_listed_unbuilt() {
    let cases = cases();
    let ids: BTreeSet<&str> = cases.case.iter().map(|case| case.id.as_str()).collect();
    let built: BTreeSet<&str> = RUNS.iter().map(|(id, _)| *id).collect();
    let unbuilt: BTreeSet<&str> = UNBUILT.iter().copied().collect();
    assert_eq!(built.len(), RUNS.len(), "a `cases!` row is declared twice");
    assert_eq!(unbuilt.len(), UNBUILT.len(), "`UNBUILT` lists a case twice");
    let listed: BTreeSet<&str> = built.union(&unbuilt).copied().collect();
    let missing: Vec<_> = ids.difference(&listed).collect();
    let stray: Vec<_> = listed.difference(&ids).collect();
    assert!(missing.is_empty(), "cases with no test: {missing:?}");
    assert!(stray.is_empty(), "tests with no case: {stray:?}");
}

/// A listed case with no `cases!` row runs to a verdict naming `scenario`,
/// never green, and without running anything.
#[test]
fn an_unbuilt_case_is_broken_on_scenario() {
    let cases = cases();
    for id in UNBUILT
        .iter()
        .filter(|id| !RUNS.iter().any(|(row, _)| row == *id))
    {
        let case = cases
            .case
            .iter()
            .find(|case| case.id == *id)
            .unwrap_or_else(|| panic!("{id} is a case in cases.toml"));
        assert!(
            scenario(case).broken.contains("scenario"),
            "{id} has a function; give it a `cases!` row"
        );
    }
}

// A0: no store, no receipt anywhere; one lap runs every unit.
fn case_a0(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    measure(&lap_in_process(&dir, "A0"), &ledger, 0)
}

/// [`lap`] in this process (CLOUD-2904): `land verify` through the library,
/// its settings scoped to this thread, the case's marker handed to the gate.
fn lap_in_process(dir: &Path, case: &str) -> Output {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt as _;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt as _;
    batten::install_process_hooks();
    let env = batten::lap_env::LapEnv {
        verify: Some(format!("{} step graph run lap", common::batten_exe())),
        published: vec![
            (MARK.to_owned(), case.to_owned()),
            (String::from("BATTEN_BIN"), common::batten_exe().to_owned()),
        ],
        ..batten::lap_env::LapEnv::default()
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = batten::land_verify_in(dir, env, &mut out, &mut err).map_or(2, |code| code as i32);
    Output {
        // A unix wait status carries the code in its second byte; a Windows
        // one is the code itself (`common::adjudicate_output`'s shape).
        #[cfg(unix)]
        status: std::process::ExitStatus::from_raw(code << 8),
        #[cfg(windows)]
        status: std::process::ExitStatus::from_raw(u32::try_from(code).unwrap_or(3)),
        stdout: out,
        stderr: err,
    }
}

// A1: a green lap at H, then the same container laps again, wired
// to a store: `pushed=0` is read from the store's refs, so a
// zero-change lap is shown to add nothing to it.
fn case_a1(_case: &Case) -> Outcome {
    same_head_again()
}

// A2: a green lap at H in one container, published; a second
// container, its own clone and state, pulls and laps at H: nothing runs.
fn case_a2(case: &Case) -> Outcome {
    scenario_a2(case)
}

// A12: `a.txt`, `f-a`'s input, is edited and left uncommitted; `f-a`
// must run, and `f-b`, whose input is clean, may still be answered.
fn case_a12(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "A12");
    assert!(first.status.success(), "{}", stderr(&first));
    common::write(&dir, "a.txt", "an uncommitted edit\n");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "A12");
    let mut outcome = measure(&out, &ledger, from);
    if stage_verdicts(&out).get("f-a").map(String::as_str) != Some("ran") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// A5: unit `f-b` red at H (its file is gone), then a lap again: it
// answers red from its receipt, runs nothing, and the lap stays red.
// E6: a branch lands by fast-forward; a lap on the target at that
// commit, then on a new branch off it. Both answer from the landed
// receipts, and retention removes nothing (CLOUD-2979).
fn case_e6(case: &Case) -> Outcome {
    landed_then_branched(case, true)
}

fn case_e7(case: &Case) -> Outcome {
    aged_a_year(case)
}

fn case_e8(case: &Case) -> Outcome {
    over_budget(case)
}

fn case_e9(case: &Case) -> Outcome {
    cut_from_pruned(case)
}

fn case_e10(case: &Case) -> Outcome {
    three_idle_laps(case)
}

fn case_v1(case: &Case) -> Outcome {
    minted_names_its_minter(case)
}

fn case_v2(case: &Case) -> Outcome {
    revoked_build(case)
}

// V3: the mint-path census flags an added off-path mint, in a library
// source, so such an engine change fails the suite. That the tree holds
// none is `receipt_mint_path::mints_over_the_tree`'s, run by `tree-gates`
// (CLOUD-2904): reading every source here cost this case its 10 ms.
fn case_v3(_case: &Case) -> Outcome {
    let mut outcome = Outcome::default();
    let added = "fn new_store() { units.put(unit_store::STEP, k, v, c); }";
    let flagged = crate::receipt_mint_path::step_writes(added) == ["new_store"];
    let judged = crate::receipt_mint_path::off_path(&[(
        "crates/batten/src/new_store.rs".to_owned(),
        added.to_owned(),
    )]);
    if !flagged || judged != ["crates/batten/src/new_store.rs: new_store"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

fn case_a6(case: &Case) -> Outcome {
    killed_after_one(case)
}

fn case_a6b(case: &Case) -> Outcome {
    killed_then_fresh(case)
}

// P8b: container one publishes into slot 5, a second writer swaps
// that slot, and one resumes into it with its stale view. A third
// clone at a commit carrying both writers' inputs answers every unit
// from the store (none lost), with no command but the plain ones.
fn case_p8b(_case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second};
    let slot = [(batten::land::receipts::SLOT_ENV, "5")];
    let origin = state_repo("scenario-p8b-origin");
    let state_git = state_repo("scenario-p8b");
    let host = https_host(
        "scenario-p8b",
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)],
    );
    let one = wired_clone("scenario-p8b", &host);
    let ledger = one.with_file_name("ledger-p8b");
    units_into(&one, &ledger);
    let states: Vec<PathBuf> = (1..=3)
        .map(|n| common::scratch(&format!("scenario-p8b-state-{n}")).join("state"))
        .collect();
    let verify = ["land", "verify"];
    let first = lap_wired_env(&one, "P8b", (&host, &states[0]), &verify, &slot);
    assert!(first.status.success(), "{}", stderr(&first));
    let two = wired_second("scenario-p8b", &one, &host);
    commit_file(&two, "b.txt", "b, from the second writer\n");
    let swap = lap_wired_env(&two, "P8b", (&host, &states[1]), &verify, &slot);
    assert!(swap.status.success(), "{}", stderr(&swap));
    commit_file(&one, "a.txt", "a, after the resume\n");
    let resumed = lap_wired_env(&one, "P8b", (&host, &states[0]), &verify, &slot);
    let three = wired_second("scenario-p8b-reader", &one, &host);
    // A TREE NO WRITER COMMITTED, so the reader's head is never a
    // writer's commit by coincidence of second and content: it
    // answers by diff and key, never by a writer's commit record.
    common::write(&three, "unread.txt", "the reader's own\n");
    commit_file(&three, "b.txt", "b, from the second writer\n");
    let pulled = lap_wired(&three, "P8b", (&host, &states[2]), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(
        &lap_wired(&three, "P8b", (&host, &states[2]), &verify),
        &ledger,
        from,
    );
    // MANUAL COUNTS THE COMMANDS BEYOND THE PLAIN ONES: the resumed
    // writer needed none if its own lap exited green.
    let manual = usize::from(!resumed.status.success());
    outcome
        .counters
        .insert(String::from("manual"), manual.to_string());
    if outcome.counters.get("ran").map(String::as_str) != Some("0") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// P11: each unit's receipt is pushed before the next unit ends; a
// wired lap is killed with `f-b` held at its start, after `f-a` (j = 1
// of n = 2) finished; a fresh container pulls and laps: `ran = n − j`.
// P6: one publishes, then one's next push is held mid-swap (the host
// reads it and never applies or answers) and killed; a reader that
// pulls during it answers every unit receipted before (`ran=0`).
fn case_p6(case: &Case) -> Outcome {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second};
    let mark = format!("p6-{}", std::process::id());
    let origin = state_repo("scenario-p6-origin");
    let state_git = state_repo("scenario-p6");
    let host = https_host(
        "scenario-p6",
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)],
    );
    let one = wired_clone("scenario-p6", &host);
    let ledger = one.with_file_name("ledger-p6");
    units_into(&one, &ledger);
    let states = (
        common::scratch(&own(case, "-state-1")).join("state"),
        common::scratch(&own(case, "-state-2")).join("state"),
    );
    let verify = ["land", "verify"];
    let first = lap_wired(&one, &mark, (&host, &states.0), &verify);
    assert!(first.status.success(), "{}", stderr(&first));
    let two = wired_second("scenario-p6", &one, &host);
    commit_file(&one, "a.txt", "a, swapped in\n");
    let before = host
        .requests()
        .iter()
        .filter(|target| target.ends_with("/git-receive-pack"))
        .count();
    // THE SWAP'S RECEIPTS ARE MINTED FIRST, UNWIRED, so no writer runs
    // a unit while the reader is measured: only the push is held.
    let minted = lap(&one, &mark);
    assert!(minted.status.success(), "{}", stderr(&minted));
    host.fault_on("/git-receive-pack", Fault::NeverAnswer);
    let mut swapping = publish_spawned(&one, &mark, (&host, &states.0));
    host.await_request_count("/git-receive-pack", before + 1);
    let pulled = lap_wired(&two, &mark, (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&ledger, 0).len();
    let read = lap_wired(&two, &mark, (&host, &states.1), &verify);
    let outcome = measure(&read, &ledger, from);
    swapping.kill().expect("SIGKILL the held writer");
    swapping.wait().expect("reap the held writer");
    let mut outcome = outcome;
    if outcome.counters.get("ran").map(String::as_str) != Some("0") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// P1: two shares of a pool each lap in their own container; their
// total `ran` is |U|, and a lap in a further container runs nothing.
fn case_p1(_case: &Case) -> Outcome {
    let pool = Pool::new("p1");
    let total = pool.run_shares(2);
    let mut outcome = pool.read();
    if total != 2 {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// P1b: P1, then a unit is added and the pool runs again: no earlier
// unit moves share, and the second pass runs only the new unit.
fn case_p1b(_case: &Case) -> Outcome {
    let pool = Pool::new("p1b");
    let _ = pool.run_shares(2);
    let before = pool.shares_of(2);
    pool.add_late_unit();
    let total = pool.run_shares(2);
    let after = pool.shares_of(2);
    let before: BTreeMap<String, usize> = before
        .into_iter()
        .filter(|(unit, _)| unit != LATE_UNIT.step)
        .collect();
    let mut outcome = measured(&[("ran", &total.to_string())]);
    if before
        .iter()
        .any(|(unit, share)| after.get(unit) != Some(share))
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// P2: share 1 laps and publishes; share 0 is killed with `f-a` held at
// its start and never returns. A later lap in a fresh container runs
// exactly that share's unfinished unit, and keys only it.
#[cfg(unix)]
fn case_p2(_case: &Case) -> Outcome {
    let pool = Pool::new("p2");
    let _ = pool.share((1, 2), true);
    let held = pool.killed_share((0, 2), "f-a");
    let mut outcome = pool.read();
    common::await_gone_fd(&held);
    let ran_now = outcome.counters.get("ran").cloned();
    if ran_now.as_deref() != Some("1") {
        outcome.broken.insert(String::from("behaviour"));
    }
    if outcome.counters.get("keys") != ran_now.as_ref() {
        outcome.broken.insert(String::from("keys"));
    }
    outcome
}

/// [`case_p2`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn case_p2(_: &Case) -> Outcome {
    unreachable!("case_p2 holds a unix process boundary")
}

// P3: two shards overlap: share 0 of 2, then the whole pool (share 0
// of 1), each pulling first. A unit both run is a duplicate, and the
// duplicates never exceed the overlap (share 0's units).
fn case_p3(_case: &Case) -> Outcome {
    let pool = Pool::new("p3");
    let narrow = pool.share((0, 2), true);
    let whole = pool.share((0, 1), true);
    let duplicated = whole.iter().filter(|unit| narrow.contains(unit)).count();
    let mut outcome = pool.read();
    if duplicated > narrow.len() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// P10: the pool laps at H; a lap in a fresh container at H+1, where
// only `a.txt` changed, runs the units H..H+1 reaches less those the
// pool receipted: `f-a` alone.
fn case_p10(_case: &Case) -> Outcome {
    let pool = Pool::new("p10");
    let _ = pool.run_shares(2);
    commit_file(&pool.one, "a.txt", "a, at H+1\n");
    let mut outcome = pool.read();
    if outcome.counters.get("ran").map(String::as_str) != Some("1") {
        outcome.broken.insert(String::from("ran"));
    }
    outcome
}

fn case_p9(case: &Case) -> Outcome {
    scenario_p9(case)
}

fn case_p7(case: &Case) -> Outcome {
    scenario_p7(case)
}

fn case_p4(_case: &Case) -> Outcome {
    let mut outcome = scenario_p4(false);
    let existing = scenario_p4(true);
    outcome.broken.extend(existing.broken);
    outcome
}

fn case_p11(_case: &Case) -> Outcome {
    killed_after_one_push("p11")
}

// P8: a container dies between two pushes: its pushed receipt answers
// the fresh reader (only `f-b` runs), and the reader's lap ends.
fn case_p8(_case: &Case) -> Outcome {
    let mut outcome = killed_after_one_push("p8");
    if outcome.counters.get("ran").map(String::as_str) != Some("1") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

fn case_a5(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    // RED WITH ITS INPUT STILL IN THE INDEX: `b.txt` becomes a
    // directory, so `cat` fails and the pathspec still selects an
    // entry to key on. A deleted input keys nothing and is no red
    // receipt at all, which is not what A5 asks.
    common::git_in(&dir, &["rm", "-q", "b.txt"]);
    common::write(&dir, "b.txt/x", "x\n");
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-qm", "f-b reads a directory"]);
    let first = lap(&dir, "A5");
    assert!(
        !first.status.success(),
        "the first lap is red: {}",
        stderr(&first)
    );
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "A5");
    let mut outcome = measure(&out, &ledger, from);
    if out.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// B1/B13: a green lap at H, then a commit that changes a path no
// unit reads; the lap at the new head runs and keys nothing.
fn case_b1(case: &Case) -> Outcome {
    after_change(case, |dir| {
        commit_file(dir, "unread.txt", "no unit reads this\n");
    })
}

// B2: a path one unit reads changes; only that unit runs.
fn case_b2(case: &Case) -> Outcome {
    after_change(case, |dir| commit_file(dir, "a.txt", "an edit\n"))
}

// B3: a path both units read changes: `k = 2`.
fn case_b3(case: &Case) -> Outcome {
    after_change(case, |dir| {
        common::write(dir, "a.txt", "an edit\n");
        commit_file(dir, "b.txt", "an edit\n");
    })
}

// B8: 50 commits whose net change is `a.txt`: as B2, one unit runs.
fn case_b8(case: &Case) -> Outcome {
    let mut outcome = after_change(case, |dir| {
        for n in 0..49 {
            commit_file(dir, "churn.txt", &format!("{n}\n"));
        }
        common::git_in(dir, &["rm", "-q", "churn.txt"]);
        commit_file(dir, "a.txt", "an edit\n");
    });
    if outcome.counters.get("ran").map(String::as_str) != Some("1") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// B16: a new file that is itself a unit: its file and its row arrive
// in one commit, and only it runs.
// C2: `f-a`'s arguments change; every unit of `f-a` runs, 0 elsewhere.
fn case_c2(case: &Case) -> Outcome {
    ran_exactly(
        after_config(case, |config| {
            config.replacen("\"--exact\"", "\"--exact\", \"--color=never\"", 1)
        }),
        1,
    )
}

// C4: a configuration part no step reads; nothing runs.
fn case_c4(case: &Case) -> Outcome {
    after_config(case, |config| format!("{config}# a part no step reads\n"))
}

// C14: the step table is reordered; nothing runs.
fn case_c14(case: &Case) -> Outcome {
    after_config(case, |config| {
        let rows: Vec<&str> = config.split("[[step]]").collect();
        let (head, steps) = rows.split_first().expect("a header and rows");
        let mut steps = steps.to_vec();
        steps.reverse();
        format!("{head}[[step]]{}", steps.join("[[step]]"))
    })
}

// C15: a step is added: `ran = |U|` for it (one unit), 0 elsewhere.
fn case_c15(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "C15");
    assert!(first.status.success(), "{}", stderr(&first));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    common::write(&dir, LATE_UNIT.file, "c.txt\n");
    commit_file(
        &dir,
        "batten.toml",
        &format!("{config}{}", unit_row(&LATE_UNIT, &ledger)),
    );
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C15");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [LATE_UNIT.step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C6: a variable no step declares changes; nothing runs.
// C1: the version of a tool one step declares changes; that step alone
// runs.
fn case_c1(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = ledger.with_file_name("judge-root");
    let version = ledger.with_file_name("judge-version");
    std::fs::write(&version, "judge 1.0\n").expect("write the version");
    let judge = version_tool(&root, &version);
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let probe = r#"tools = [["batten", "step", "config", "--", "version"]"#;
    let declaring = format!(
        r#"tools = [["batten", "step", "config", "--", "version"], [{:?}, "--version"]"#,
        judge.display().to_string()
    );
    assert!(config.contains(probe), "the fixture's rows carry the probe");
    commit_file(&dir, "batten.toml", &config.replacen(probe, &declaring, 1));
    let first = lap(&dir, "C1");
    assert!(first.status.success(), "{}", stderr(&first));
    std::fs::write(&version, "judge 2.0\n").expect("move the version");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C1");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// B18: a step with no units gains its first, its row and file in one
// commit after a green lap; that unit alone runs.
fn case_b18(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "B18");
    assert!(first.status.success(), "{}", stderr(&first));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    common::write(&dir, LATE_UNIT.file, "c.txt\n");
    commit_file(
        &dir,
        "batten.toml",
        &format!("{config}{}", unit_row(&LATE_UNIT, &ledger)),
    );
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "B18");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    // `ran` judges the count; behaviour, a lone unit that is not f-c.
    if ran_now.len() == 1 && ran_now != [LATE_UNIT.step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// A11: a unit reads a file git ignores; a second container holding
// different content there, after pulling the first's receipts, runs
// that unit.
fn case_a11(_case: &Case) -> Outcome {
    let pool = Pool::new("a11");
    common::write(&pool.one, ".gitignore", "ignored.txt\n");
    let config = std::fs::read_to_string(pool.one.join("batten.toml")).expect("the config");
    commit_file(
        &pool.one,
        "batten.toml",
        &format!("{config}{}", unit_row(&IGNORED, &pool.ledger)),
    );
    pushed(&pool, &pool.one, "HEAD:refs/heads/work");
    let tag = format!("a11-{}", std::process::id());
    let (one, one_state) = pool.container();
    common::write(&one, IGNORED.file, "one\n");
    let first = lap_wired(&one, &tag, (&pool.host, &one_state), &["land", "verify"]);
    assert!(first.status.code().is_some(), "{}", stderr(&first));
    let (two, two_state) = pool.container();
    common::write(&two, IGNORED.file, "two\n");
    let pulled = lap_wired(&two, &tag, (&pool.host, &two_state), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&pool.ledger, 0).len();
    let out = lap_wired(&two, &tag, (&pool.host, &two_state), &["land", "verify"]);
    let ran_now = ran(&pool.ledger, from);
    let mut outcome = measure(&out, &pool.ledger, from);
    if ran_now != [IGNORED.step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// E5: two branches in two containers make the identical change; the
// second, after pulling the first's receipts, runs nothing.
fn case_e5(_case: &Case) -> Outcome {
    let pool = Pool::new("e5");
    let tag = format!("e5-{}", std::process::id());
    let change = |dir: &Path, branch: &str| {
        common::git_in(dir, &["checkout", "-q", "-b", branch]);
        commit_file(dir, UNITS[0].file, "the same change\n");
    };
    let (one, one_state) = pool.container();
    change(&one, "one");
    pushed(&pool, &one, "HEAD:refs/heads/one");
    let first = lap_wired(&one, &tag, (&pool.host, &one_state), &["land", "verify"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let (two, two_state) = pool.container();
    change(&two, "two");
    let pulled = lap_wired(&two, &tag, (&pool.host, &two_state), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&pool.ledger, 0).len();
    let out = lap_wired(&two, &tag, (&pool.host, &two_state), &["land", "verify"]);
    measure(&out, &pool.ledger, from)
}

// G6: a path outside every step's read set changes; nothing runs.
fn case_g6(case: &Case) -> Outcome {
    after_change(case, |dir| {
        commit_file(dir, "unread.txt", "unread\n");
    })
}

// G7: a path inside one step's read set changes; that step runs.
fn case_g7(case: &Case) -> Outcome {
    after_change(case, |dir| {
        commit_file(dir, UNITS[0].file, "changed\n");
    })
}

// R1: f-b red at H; a change reaching only f-a runs f-a alone, and the
// step stays red.
fn case_r1(case: &Case) -> Outcome {
    after_red(
        case,
        |dir| commit_file(dir, UNITS[0].file, "changed\n"),
        &[UNITS[0].step],
        true,
    )
}

// R2: f-b red at H; a change to what f-b reads runs f-b alone.
fn case_r2(case: &Case) -> Outcome {
    after_red(
        case,
        |dir| {
            std::fs::remove_dir_all(dir.join(UNITS[1].file)).expect("drop f-b's directory");
            commit_file(dir, UNITS[1].file, "back\n");
        },
        &[UNITS[1].step],
        false,
    )
}

// R3: f-b red at H in one container; a fresh container that pulls
// laps again: nothing runs, and the step is still red.
fn case_r3(_case: &Case) -> Outcome {
    let pool = Pool::new("r3");
    red_but_keyed(&pool.one);
    pushed(&pool, &pool.one, "HEAD:refs/heads/work");
    let tag = format!("r3-{}", std::process::id());
    let (one, one_state) = pool.container();
    let first = lap_wired(&one, &tag, (&pool.host, &one_state), &["land", "verify"]);
    assert!(!first.status.success(), "f-b is red at H");
    let (two, two_state) = pool.container();
    let pulled = lap_wired(&two, &tag, (&pool.host, &two_state), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&pool.ledger, 0).len();
    let out = lap_wired(&two, &tag, (&pool.host, &two_state), &["land", "verify"]);
    let mut outcome = measure(&out, &pool.ledger, from);
    if out.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// D1: the target moves at a path no step reads; HEAD unchanged.
fn case_d1(case: &Case) -> Outcome {
    after_target_moves(case, |dir| {
        commit_file(dir, "unread.txt", "unread\n");
    })
}

// D2: the target moves at a path one step reads; HEAD unchanged. Every
// unit still reads what its receipt was keyed on, so nothing runs.
fn case_d2(case: &Case) -> Outcome {
    let outcome = after_target_moves(case, |dir| {
        commit_file(dir, UNITS[0].file, "moved on main\n");
    });
    ran_exactly(outcome, 0)
}

// D10: the target, moved at a path f-a reads, is merged into the
// branch: f-a, which has no receipt for the merged content, runs.
fn case_d10(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    target_is_main(&dir);
    common::git_in(&dir, &["checkout", "-q", "-b", "feature"]);
    let first = lap(&dir, "D10");
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    commit_file(&dir, UNITS[0].file, "moved on main\n");
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    common::git_in(&dir, &["checkout", "-q", "feature"]);
    common::git_in(&dir, &["merge", "-q", "--no-edit", "main"]);
    let from = ran(&ledger, 0).len();
    ran_exactly(measure(&lap(&dir, "D10"), &ledger, from), 1)
}

// D3b: as D3, but the target's new tip was never lapped: the unit
// reading the target-moved path has no receipt and runs; nothing else.
fn case_d3b(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    target_is_main(&dir);
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    commit_file(&dir, UNITS[1].file, "topic\n");
    let first = lap(&dir, "D3b");
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    commit_file(&dir, UNITS[0].file, "moved\n");
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    common::git_in(&dir, &["checkout", "-q", "topic"]);
    common::git_in(&dir, &["rebase", "-q", "main"]);
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "D3b");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if !out.status.success() || ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// D5: the branch is squashed to one commit with its tree unchanged.
fn case_d5(case: &Case) -> Outcome {
    after_change(case, |dir| {
        let tree = common::git_in(dir, &["rev-parse", "HEAD^{tree}"]);
        let squashed = common::git_in(dir, &["commit-tree", tree.trim(), "-m", "squashed"]);
        common::git_in(dir, &["reset", "-q", "--hard", squashed.trim()]);
    })
}

// D7: the tip's change is cherry-picked onto another branch from its
// parent, so the new branch's tree is the lapped one: nothing runs.
fn case_d7(case: &Case) -> Outcome {
    let outcome = after_change(case, |dir| {
        commit_file(dir, UNITS[0].file, "picked\n");
        let lapped = lap(dir, &case.id);
        assert!(lapped.status.success(), "{}", stderr(&lapped));
        let tip = common::git_in(dir, &["rev-parse", "HEAD"]);
        common::git_in(dir, &["checkout", "-q", "-b", "other", "HEAD~1"]);
        common::git_in(dir, &["cherry-pick", tip.trim()]);
    });
    ran_exactly(outcome, 0)
}

// D8: the branch is renamed; nothing runs.
fn case_d8(case: &Case) -> Outcome {
    after_change(case, |dir| {
        common::git_in(dir, &["branch", "-m", "renamed"]);
    })
}

// C3: a configuration part one step reads changes; that step alone
// runs. `update_notice` is a part no verb's verdict reads.
fn case_c3(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let probe = r#"tools = [["batten", "step", "config", "--", "version"]"#;
    let reading = r#"tools = [["batten", "step", "config", "--", "version", "update_notice"]"#;
    assert!(config.contains(probe), "the fixture's rows carry the probe");
    let config = config
        .replacen("version = 1\n", "version = 1\nupdate_notice = true\n", 1)
        .replacen(probe, reading, 1);
    commit_file(&dir, "batten.toml", &config);
    let first = lap(&dir, "C3");
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(
        &dir,
        "batten.toml",
        &config.replacen("update_notice = true", "update_notice = false", 1),
    );
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C3");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C6b: a unit reads a variable its row does not declare; the lap
// fails rather than recording a receipt blind to it.
fn case_c6b(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(
        &dir,
        "batten.toml",
        &format!("{config}{}", unit_row(&ENV_READER, &ledger)),
    );
    let out = lap_env(&dir, "C6b", None, &[("CONFORMANCE_UNDECLARED", "set")]);
    let mut outcome = measure(&out, &ledger, 0);
    if out.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C9, G9: the engine is rebuilt, the scheme unchanged; nothing runs.
fn case_c9(case: &Case) -> Outcome {
    engine_rebuilt(case)
}

// A3: A2, the fresh container on a rebuilt engine of the same scheme.
fn case_a3(case: &Case) -> Outcome {
    let root = common::scratch(&own(case, "-engine"));
    let verify = rebuilt_verify(&root);
    scenario_a2_with(case, &[("LAND_VERIFY", &verify)])
}

// C11: the checkout and its git directory move, every unit file's
// mtime moves, and the lap runs under another hostname, user, zone and
// job count; nothing runs. THE CLOCK ITSELF IS THE RESIDUE: no process
// here can move the kernel's clock, so the zone stands in for it.
fn case_c11(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "C11");
    assert!(first.status.success(), "{}", stderr(&first));
    let later = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(2_000_000_000);
    for unit in &UNITS {
        std::fs::File::options()
            .write(true)
            .open(dir.join(unit.file))
            .and_then(|file| file.set_modified(later))
            .expect("move a unit file's mtime");
    }
    let moved = dir.with_file_name("repo-moved");
    std::fs::rename(&dir, &moved).expect("move the checkout");
    let from = ran(&ledger, 0).len();
    let out = lap_env(
        &moved,
        "C11",
        None,
        &[
            ("HOSTNAME", "elsewhere"),
            ("USER", "someone-else"),
            ("TZ", "Pacific/Kiritimati"),
            ("CARGO_BUILD_JOBS", "1"),
        ],
    );
    measure(&out, &ledger, from)
}

// C12: the remote value one step reads, unchanged, runs nothing; then
// changed, runs that step (measured).
fn case_c12(case: &Case) -> Outcome {
    let (dir, ledger, value) = tooled(case);
    let from = ran(&ledger, 0).len();
    let unchanged = lap(&dir, "C12");
    let quiet = unchanged.status.success() && ran(&ledger, from).is_empty();
    // THE STATED COUNTERS ARE THE UNCHANGED VALUE'S (`ran=0`); the moved
    // value's lap is held by `behaviour`: the step reading it, and only it,
    // runs. Measured on the moved lap, `ran=0` held only while a same-head
    // record answered without asking the tool (C12b).
    let mut outcome = measure(&unchanged, &ledger, from);
    std::fs::write(&value, "value 2\n").expect("move the value");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C12");
    let ran_now = ran(&ledger, from);
    if !quiet || !out.status.success() || ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("moved_ran"), ran_now.join(","));
    }
    outcome
}

// C12b: the remote is unreachable (the tool fails): the step runs or
// fails, never a skip.
fn case_c12b(case: &Case) -> Outcome {
    let (dir, ledger, value) = tooled(case);
    std::fs::remove_file(&value).expect("make the remote unreachable");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C12b");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if out.status.success() && !ran_now.iter().any(|unit| unit == UNITS[0].step) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C5: a variable one step declares changes value; that step alone runs.
fn case_c5(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let probe = r#"tools = [["batten", "step", "config", "--", "version"]"#;
    let declaring = r#"tools = [["batten", "step", "config", "--", "version"], ["batten", "step", "env", "--", "CONFORMANCE_DECLARED"]"#;
    assert!(config.contains(probe), "the fixture's rows carry the probe");
    commit_file(&dir, "batten.toml", &config.replacen(probe, declaring, 1));
    let first = lap_env(&dir, "C5", None, &[("CONFORMANCE_DECLARED", "one")]);
    assert!(first.status.success(), "{}", stderr(&first));
    let from = ran(&ledger, 0).len();
    let out = lap_env(&dir, "C5", None, &[("CONFORMANCE_DECLARED", "two")]);
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// P1c: P1 twice, the shares lapping in opposite orders, so the record
// a reader finds last is the other share's; both readers' counters
// are the same.
fn case_p1c(_case: &Case) -> Outcome {
    let forward = Pool::new("p1c-forward");
    let _ = forward.share((0, 2), true);
    let _ = forward.share((1, 2), true);
    let backward = Pool::new("p1c-backward");
    let _ = backward.share((1, 2), true);
    let _ = backward.share((0, 2), true);
    let mut outcome = forward.read();
    let other = backward.read();
    let compared = ["ran", "keys", "diffs", "diff_base", "records", "pushed"];
    if compared
        .iter()
        .any(|name| outcome.counters.get(*name) != other.counters.get(*name))
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// E1: a new branch at a lapped target tip, no change, in a fresh
// container: as A2, nothing runs. E2: as E1 with one unit changed:
// that unit alone runs, keyed against the target.
// E11: E1, E2, E3, A2, D4 and F5, each in a depth-1 clone and in a
// clone without blobs, its counters equal to the full clone's.
fn case_e11(case: &Case) -> Outcome {
    partial_clones(case)
}

fn case_e1(case: &Case) -> Outcome {
    off_target(case, false)
}

fn case_e2(case: &Case) -> Outcome {
    off_target(case, true)
}

// E3: the target moves past its lapped tip by a commit reaching
// `f-b` (r = 1); a branch cut there changes `f-a`: both run.
fn case_e3(_case: &Case) -> Outcome {
    unlapped_target(("", &[]))
}

// E4: ten branches, each one unit different, in ten containers at
// once: each runs one unit, ten in all.
fn case_e4(_case: &Case) -> Outcome {
    ten_branches()
}

// X6 at K6: a wired lap held at its FIRST unit, before it ran. The
// step's record at (step, HEAD) was handed to the drain, which publishes it
// without blocking the unit; once the lap ends the shared store holds it.
// X6b at K2 and K3 (the engine's stop seam), K5 (a push that never answers)
// and K6 (the first unit held): stopped there, the next run writes the record
// and runs every unit it needs; after K6, a run after that writes none.
fn case_x6b(case: &Case) -> Outcome {
    record_after_a_stop(case)
}

fn case_x6(case: &Case) -> Outcome {
    record_before_first_unit(case)
}

// X7 at K13: a green lap published, then its local store torn mid-file.
// The next lap sets the torn file aside and refetches: it reads nothing from
// what survived, runs no unit the store already holds a receipt for, and
// leaves nothing unpushed.
// and at K3 (the case author's 6 Dec ruling: the local log IS the store):
// a wired lap killed inside a put, before its commit. The next run opens the
// store as it is, keeps every row committed before the kill, pushes them, and
// sets nothing aside.
fn case_x7(case: &Case) -> Outcome {
    let mut outcome = torn_store_refetched(case);
    if !killed_mid_put(case) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// X8 at K14 (a retention pass between two groups) and K15 (a slot publish
// before its compare-and-swap): killed there, the next lap exits green and the
// one after it too, so a second pass completes; at worst units run again.
fn case_x8(case: &Case) -> Outcome {
    stopped_retention_and_publish(case)
}

// X9 at K16 (worktree creation), K17 (worktree removal, on a red lap), K18
// (the parent killed, a unit child alive) and K24 (a git child's lock file
// and half-made worktree entry left behind): the next run leaves no stale
// worktree, lock file or held process, a clean checkout, and `manual=0`.
fn case_x9(case: &Case) -> Outcome {
    leftovers_cleared(case, &X9_KINDS)
}

/// X9's stop points, each judged in a test of its own (CLOUD-2904): each
/// builds a fixture of its own, and `manual` sums over them, so the case
/// holds exactly when every point's `manual` is 0.
const X9_KINDS: [&str; 4] = ["k16", "k17", "k18", "k24"];

// X10 at K20 (a second lap in the same container while the first is alive)
// and K20b (a new commit, and a lap at it, while the old lap is alive): both
// proceed or exactly one does, the store still opens, and neither ends in a
// refusal that needs an operator (exit 2).
fn case_x10(case: &Case) -> Outcome {
    two_laps_at_once(case)
}

// X7b at K13 with the store unreachable: a green lap, then its local
// store torn mid-file, then every store request failing. Every unit
// is a candidate and runs; nothing refuses (exit 2).
fn case_x7b(case: &Case) -> Outcome {
    torn_store_unreachable(case)
}

// X13: the store refuses, every time, any push carrying a row of
// `f-b` (a pre-receive rule of its own). The rows it refuses are
// dropped and counted; the rest publish, the lap exits green, and no
// command beyond the plain one is needed (`manual=0`).
fn case_x13(case: &Case) -> Outcome {
    store_refuses_a_row(case)
}

// X15, the network kinds: each store operation fails once with a
// server error, a rate limit, an expired credential or a reset.
fn case_x15(case: &Case) -> Outcome {
    operations_fail(case)
}

// X12 at K21, K22 and K23: a lap's push the store applies with its
// reply lost, or applies in part; the same command again. The store
// then holds exactly what an uninterrupted lap leaves: no duplicate,
// nothing lost (I4).
fn case_x12(case: &Case) -> Outcome {
    use crate::common::state_host::Fault;
    let control = stopped_push(case, "control", None);
    let mut outcome = measured(&[]);
    for (label, fault) in [("k21", Fault::ApplyDropReply), ("k22", Fault::ApplyInPart)] {
        if stopped_push(case, label, Some(fault)) != control {
            outcome.broken.insert(String::from("behaviour"));
        }
    }
    outcome
}

/// E4: ten branches, each one unit different, in ten containers at once.
fn ten_branches() -> Outcome {
    let pool = Pool::new("e4");
    let (seed, seed_state) = pool.container();
    let tag = format!("e4-{}", std::process::id());
    let first = lap_wired(&seed, &tag, (&pool.host, &seed_state), &["land", "verify"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let containers: Vec<(PathBuf, PathBuf)> = (0..10).map(|_| pool.container()).collect();
    let from = ran(&pool.ledger, 0).len();
    let each: Vec<bool> = std::thread::scope(|scope| {
        let handles: Vec<_> = containers
            .iter()
            .enumerate()
            .map(|(n, (dir, state))| {
                let (host, tag) = (&pool.host, &tag);
                scope.spawn(move || {
                    let pulled = lap_wired(dir, tag, (host, state), &["receipt", "pull"]);
                    assert!(pulled.status.success(), "{}", stderr(&pulled));
                    common::git_in(dir, &["checkout", "-q", "-b", &format!("e4-{n}")]);
                    commit_file(dir, UNITS[0].file, &format!("branch {n}\n"));
                    // THE LEDGER IS SHARED and the engine prints no
                    // per-lap count, so each lap answers whether it
                    // exited green: each branch's distinct `f-a` must
                    // run, so ten green laps summing to ten is one each.
                    lap_wired(dir, tag, (host, state), &["land", "verify"])
                        .status
                        .success()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("a branch's lap"))
            .collect()
    });
    let total = ran(&pool.ledger, from).len();
    // `ran` IS EACH LAP'S, as "each `ran=1`" states it: every green lap ran
    // its own branch's `f-a` at least once, so ten green laps that sum to ten
    // ran exactly one each. Where that does not hold, the sum is reported and
    // the case breaks.
    let one_each = each.iter().all(|&green| green) && each.len() == 10 && total == 10;
    let per_lap = if one_each { 1 } else { total };
    let mut outcome = measured(&[("ran", &per_lap.to_string()), ("total", &total.to_string())]);
    if !one_each {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

fn case_c6(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap_env(&dir, "C6", None, &[("CONFORMANCE_UNDECLARED", "one")]);
    assert!(first.status.success(), "{}", stderr(&first));
    let from = ran(&ledger, 0).len();
    let out = lap_env(&dir, "C6", None, &[("CONFORMANCE_UNDECLARED", "two")]);
    measure(&out, &ledger, from)
}

fn case_b16(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "B16");
    assert!(first.status.success(), "{}", stderr(&first));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the fixture's config");
    common::write(&dir, LATE_UNIT.file, "c.txt\n");
    commit_file(
        &dir,
        "batten.toml",
        &format!("{config}{}", unit_row(&LATE_UNIT, &ledger)),
    );
    let from = ran(&ledger, 0).len();
    measure(&lap(&dir, "B16"), &ledger, from)
}

// B4: a new file in the directory one unit lists; that unit alone runs.
fn case_b4(case: &Case) -> Outcome {
    with_unit(case, &LISTER, &[("k/one.txt", "one\n")], |dir| {
        commit_file(dir, "k/two.txt", "two\n");
    })
}

// B5: the path one unit probed and found absent now exists; it runs.
fn case_b5(case: &Case) -> Outcome {
    with_unit(case, &PROBE, &[], |dir| {
        commit_file(dir, "maybe.txt", "here\n");
    })
}

// B14: the unit's pointer moves, so it reads a new path: it runs, and
// the lap after runs nothing.
fn case_b14(case: &Case) -> Outcome {
    with_unit_then(
        case,
        &POINTER,
        &[
            ("ptr.txt", "d1.txt\n"),
            ("d1.txt", "one\n"),
            ("d2.txt", "two\n"),
        ],
        |dir| commit_file(dir, "ptr.txt", "d2.txt\n"),
        |dir, ledger| {
            let from = ran(ledger, 0).len();
            let after = lap(dir, "B14");
            after.status.success() && ran(ledger, from).is_empty()
        },
    )
}

// B9b: the unit read x at A and y at B; back at A a change to y runs
// nothing (measured), then a change to x runs it.
fn case_b9b(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    for (path, text) in [("ptr.txt", "x.txt\n"), ("x.txt", "x\n"), ("y.txt", "y\n")] {
        common::write(&dir, path, text);
    }
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(
        &dir,
        "batten.toml",
        &format!("{config}{}", unit_row(&POINTER, &ledger)),
    );
    let laps_green = |dir: &Path| {
        let out = lap(dir, "B9b");
        assert!(out.status.success(), "{}", stderr(&out));
    };
    laps_green(&dir);
    commit_file(&dir, "ptr.txt", "y.txt\n");
    laps_green(&dir);
    commit_file(&dir, "ptr.txt", "x.txt\n");
    laps_green(&dir);
    commit_file(&dir, "y.txt", "y moved\n");
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, "B9b"), &ledger, from);
    commit_file(&dir, "x.txt", "x moved\n");
    let then = ran(&ledger, 0).len();
    laps_green(&dir);
    if ran(&ledger, then) != [POINTER.step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// B11: a commit with an empty tree diff; nothing runs.
fn case_b11(case: &Case) -> Outcome {
    after_change(case, |dir| {
        common::git_in(dir, &["commit", "-q", "--allow-empty", "-m", "empty"]);
    })
}

// B12: the tip's message is amended: as B11.
fn case_b12(case: &Case) -> Outcome {
    let mut outcome = after_change(case, |dir| {
        common::git_in(dir, &["commit", "-q", "--amend", "-m", "amended"]);
    });
    if outcome.counters.get("ran").map(String::as_str) != Some("0") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// B9: A → B → A. Laps at A and at B, then the tree returns to A.
fn case_b9(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "B9");
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "a.txt", "an edit\n");
    let second = lap(&dir, "B9");
    assert!(second.status.success(), "{}", stderr(&second));
    commit_file(&dir, "a.txt", "a.txt\n");
    let from = ran(&ledger, 0).len();
    measure(&lap(&dir, "B9"), &ledger, from)
}

// B22: a comment-only edit to a `.rs` file no unit reads (CLOUD-3123): the
// lap is scenario `c`, and nothing runs.
fn case_b22(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    commit_file(&dir, "note.rs", "fn note() {}\n");
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "note.rs", "// a comment\nfn note() {}\n");
    let from = ran(&ledger, 0).len();
    measure(&lap(&dir, &case.id), &ledger, from)
}

// B21: laps at H and H+1, then a reset to H: as A1.
fn case_b21(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, "B21");
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "a.txt", "an edit\n");
    let second = lap(&dir, "B21");
    assert!(second.status.success(), "{}", stderr(&second));
    common::git_in(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "B21");
    let mut outcome = measure(&out, &ledger, from);
    if !out.status.success() || outcome.counters.get("ran").map(String::as_str) != Some("0") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// T1: unit `f-b` never returns. Before it starts the lap names the
// wait, so the lap record's last line is that `wait` line; killed
// there, `f-b` minted nothing and the same command runs it alone.
fn case_t1(case: &Case) -> Outcome {
    scenario_t1(case)
}

// X11: a running unit is killed (`f-b`, held at its start, gets
// SIGKILL; the lap itself lives). No receipt for it, the step fails,
// and the next lap runs that unit only. R4 is the same: a unit the
// kernel kills mints no receipt, and the next lap runs it alone.
#[cfg(unix)]
fn case_x11(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("x11-{}", std::process::id());
    let mut child = lap_held(&dir, &case, ("f-b", false), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let pid = rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid");
    rustix::process::kill_process(pid, rustix::process::Signal::KILL)
        .expect("SIGKILL the running unit");
    let killed = child.wait().expect("the lap ends on its own");
    let from = ran(&ledger, 0).len();
    let again = lap(&dir, &case);
    let mut outcome = measure(&again, &ledger, from);
    if killed.success() || !again.status.success() || ran(&ledger, from) != ["f-b"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`case_x11`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn case_x11(_: &Case) -> Outcome {
    unreachable!("case_x11 holds a unix process boundary")
}

// X5 at K12: the lap is killed between two steps (`f-a` recorded,
// `f-b` held before it ran). The next run is the run an uninterrupted
// lap would have left: `f-b` alone, then a lap that runs nothing.
#[cfg(unix)]
fn case_x5(case: &Case) -> Outcome {
    let k11 = own(case, "-k11");
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("x5-{}", std::process::id());
    let mut child = lap_held(&dir, &case, ("f-b", false), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    let from = ran(&ledger, 0).len();
    let resumed = lap(&dir, &case);
    common::await_gone_fd(&pidfd);
    let resumed_ran = ran(&ledger, from);
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, &case), &ledger, from);
    outcome.counters.insert(
        String::from("k12"),
        format!(
            "{:?} {resumed_ran:?} {}",
            resumed.status.code(),
            procs_left(&case)
        ),
    );
    if !resumed.status.success() || resumed_ran != ["f-b"] || procs_left(&case) != 0 {
        outcome.broken.insert(String::from("behaviour"));
    }
    let k11 = k11_resumes_as_uninterrupted(&k11);
    outcome.counters.insert(String::from("k11"), k11.clone());
    if k11 != "ok" {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`case_x5`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn case_x5(_: &Case) -> Outcome {
    unreachable!("case_x5 holds a unix process boundary")
}

/// X5 at K11: the lap's push lands at the store and its reply never comes,
/// so the receipt is pushed and the step has not exited; the lap is killed
/// there. The next lap then runs nothing (A1), and so does the one after.
#[cfg(unix)]
fn k11_resumes_as_uninterrupted(name: &str) -> String {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let wired = |label: &str| {
        let name = format!("{name}-{label}");
        let origin = state_repo(&format!("{name}-origin"));
        let state_git = state_repo(&name);
        let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
        let one = wired_clone(&name, &host);
        let ledger = one.with_file_name("ledger-k11");
        units_into(&one, &ledger);
        let state = common::scratch(&format!("{name}-state")).join("state");
        (host, one, ledger, state)
    };
    let mark = format!("{name}-{}", std::process::id());
    // THE LAST PUSH IS K11: the first is the record written owed at the
    // step's start, before any unit runs. An uninterrupted lap counts them.
    let (control, dir, _, state) = wired("control");
    let _ = lap_wired(&dir, &mark, (&control, &state), &["land", "verify"]);
    let pushes = control
        .requests()
        .iter()
        .filter(|target| target.ends_with("git-receive-pack"))
        .count();
    if pushes == 0 {
        return String::from("an uninterrupted lap pushed nothing");
    }
    let (host, one, ledger, state) = wired("held");
    for _ in 1..pushes {
        host.fault_on("git-receive-pack", Fault::Answer);
    }
    host.fault_on("git-receive-pack", Fault::ApplyNeverAnswer);
    let mut child = lap_wired_command(&one, &mark, (&host, &state), &["land", "verify"], &[])
        .spawn()
        .expect("start the lap");
    host.await_applied("git-receive-pack", pushes);
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    let from = ran(&ledger, 0).len();
    let next = lap_wired(&one, &mark, (&host, &state), &["land", "verify"]);
    let next_ran = ran(&ledger, from).len();
    let from = ran(&ledger, 0).len();
    let after = lap_wired(&one, &mark, (&host, &state), &["land", "verify"]);
    let after_ran = ran(&ledger, from).len();
    if next.status.success() && after.status.success() && next_ran == 0 && after_ran == 0 {
        String::from("ok")
    } else {
        format!(
            "next {:?} ran {next_ran}, after {:?} ran {after_ran}: {}",
            next.status.code(),
            after.status.code(),
            stderr(&next)
                .lines()
                .filter(|line| line.contains("deny") || line.contains("error"))
                .collect::<Vec<_>>()
                .join(" | ")
        )
    }
}

// T2, T3: a store call the host never answers. Before it starts the
// verb names the wait, so the record's last line is that `wait` line;
// killed there, the same command again completes.
fn case_t2(case: &Case) -> Outcome {
    held_store_call(&case.id)
}

// T4: every store request fails for the whole lap. The lap still
// judges every unit against the local store, exits not green, and
// says how many receipts it could not push.
fn case_t4(case: &Case) -> Outcome {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let origin = state_repo("scenario-t4-origin");
    let state_git = state_repo("scenario-t4");
    let host = https_host(
        "scenario-t4",
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)],
    );
    let one = wired_clone("scenario-t4", &host);
    let ledger = one.with_file_name("ledger-t4");
    units_into(&one, &ledger);
    for _ in 0..256 {
        host.fault_on("git-upload-pack", Fault::Fail);
        host.fault_on("git-receive-pack", Fault::Fail);
    }
    let state = common::scratch(&own(case, "-state")).join("state");
    let out = lap_wired(&one, "T4", (&host, &state), &["land", "verify"]);
    let mut outcome = measure(&out, &ledger, 0);
    if out.status.success() || outcome.counters.get("unpushed") != outcome.counters.get("ran") {
        outcome.broken.insert(String::from("behaviour"));
        // WHICH ROWS COUNTED: every unexported step-table row with a verdict
        // address, its step and key, so an `unpushed` past `ran` names them.
        let rows = batten_facts::unit_store::open(
            &one.join(".git").join("batten-records").join("units.redb"),
        )
        .ok()
        .and_then(|units| units.unexported(batten_facts::unit_store::STEP).ok())
        .unwrap_or_default();
        let named: Vec<String> = rows
            .iter()
            .filter(|row| row.key.ends_with(b"\0pass") || row.key.ends_with(b"\0fail"))
            .map(|row| String::from_utf8_lossy(&row.key).replace('\0', "|"))
            .collect();
        outcome
            .counters
            .insert(String::from("unpushed_rows"), named.join(" "));
    }
    outcome
}

// T5: the store fails one push mid-lap and then answers again. The
// drainer's later pass carries what the failed one left, so the lap
// exits with `unpushed=0` and green.
fn case_t5(case: &Case) -> Outcome {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let origin = state_repo("scenario-t5-origin");
    let state_git = state_repo("scenario-t5");
    let host = https_host(
        "scenario-t5",
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)],
    );
    let one = wired_clone("scenario-t5", &host);
    let ledger = one.with_file_name("ledger-t5");
    units_into(&one, &ledger);
    host.fault_on("git-receive-pack", Fault::Fail);
    let state = common::scratch(&own(case, "-state")).join("state");
    let out = lap_wired(&one, "T5", (&host, &state), &["land", "verify"]);
    let mut outcome = measure(&out, &ledger, 0);
    if !out.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

fn case_t7(case: &Case) -> Outcome {
    skewed_times(case)
}

// T8: the engine pin moves on the branch while a lap holds `f-b`
// (`f-a` already receipted). Re-invoked after the move, the lap runs
// `f-b` and never `f-a`: a pin move is not a change to what it read.
fn case_t8(case: &Case) -> Outcome {
    pin_moves(case)
}

// T6: the disk fills while a receipt is logged. A green lap at H,
// then `a.txt` changes, so only `f-a` is owed; the next lap holds `f-a`
// at its start while its `step run` gets a one-byte file-size limit,
// so the receipt's write fails as on a full disk. That lap fails, and
// the next, with space back, runs only the owed unit.
fn case_t6(case: &Case) -> Outcome {
    disk_fills(case)
}

// T9, a lock: a second lap waits on the step lock the first holds
// at `f-b`. Its wait is the record's last line; killed there, and
// the first lap released, the same command again proceeds.
fn case_t9(case: &Case) -> Outcome {
    lock_held(case)
}

fn case_d3(case: &Case) -> Outcome {
    rebased_onto_lapped_target(case)
}

fn case_a7(case: &Case) -> Outcome {
    pass_and_failure_at_one_key(case)
}

// F1: 2,000 commits and 79 steps, no change: the second lap's
// counters are A1's, so neither history nor step count costs a lap.
fn case_f1(case: &Case) -> Outcome {
    at_scale(case, "A1", |_| {})
}

// F2: F1 plus a one-path change: the counters are B2's.
fn case_f2(case: &Case) -> Outcome {
    at_scale(case, "B2", |dir| commit_file(dir, "a.txt", "an edit\n"))
}

// F4: a store holding 1,000,000 receipts and 1,000,000 step records
// over 10,000 branches, and 10,000 published entries not yet
// imported: A1's, A2's, B2's and E2's counters do not move with it.
// The remote entries are seeded on the store host's refs directly,
// after the pull, so the measured lap is the one that meets them.
fn case_f4(case: &Case) -> Outcome {
    // A1 AND B2 AS THEY RUN THEMSELVES, wired, over the seeded store, so
    // `compiles` and `pushed` are measured rather than missing.
    let mut outcome = wired_again("f4-a1", |dir, _| seed_store(dir), |_| {});
    if !states_hold(&outcome, &["A1"]) {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("a1"), format!("{:?}", outcome.counters));
    }
    let changed = wired_again(
        "f4-b2",
        |dir, _| seed_store(dir),
        |dir| commit_file(dir, "a.txt", "an edit\n"),
    );
    if !states_hold(&changed, &["B2"]) {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("b2"), format!("{:?}", changed.counters));
    }
    let fresh = scenario_a2_over(case, &[], ("", &[]), |_, _| {}, seed_both);
    if !states_hold(&fresh, &["A1", "A2"]) {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("fresh"), format!("{:?}", fresh.counters));
    }
    let branched = off_target_over(case, true, ("", &[]), seed_both);
    if !states_hold(&branched, &["E2"]) || !branched.broken.is_empty() {
        outcome.broken.insert(String::from("behaviour"));
        outcome.counters.insert(
            String::from("branched"),
            format!("{:?} broke {:?}", branched.counters, branched.broken),
        );
    }
    outcome
}

// F3: one journaled step of 300 units, one changed: B2's counters,
// and the store traffic of the same change over two units.
fn case_f3(case: &Case) -> Outcome {
    journaled_at(case, JOURNALED_UNITS)
}

// F5: a fresh container on the 2,000-commit branch: as A2, whose own
// expectation is A1's counters plus one record listing.
fn case_f5(case: &Case) -> Outcome {
    let mut outcome = scenario_a2_over(case, &[], ("", &[]), scale_into, |_, _| {});
    if !states_hold(&outcome, &["A1", "A2"]) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

fn case_p5(case: &Case) -> Outcome {
    opposite_verdicts(case)
}

// A3b: one container laps on engine N, a rebuilt N+1, then N again.
fn case_a3b(case: &Case) -> Outcome {
    engines_in_turn(case)
}

// B19: one engine source file changes; no fixture unit compiles or
// reads engine source, so nothing runs (no key holds the engine's
// sources or digest).
fn case_b19(case: &Case) -> Outcome {
    after_change(case, |dir| {
        commit_file(dir, "crates/batten/src/lib.rs", "// an engine edit\n");
    })
}

// C8: the scheme rises by one; every unit of every step runs.
fn case_c8(case: &Case) -> Outcome {
    scheme_raised(case)
}

// C13: laps on schemes v, v + 1 and v at one head, one store.
fn case_c13(case: &Case) -> Outcome {
    schemes_in_turn(case)
}

// A4: a green lap at H, then three laps: the same lap again stores
// nothing new (I7), so the receipt rows after the third are the first's.
fn case_a4(case: &Case) -> Outcome {
    laps_again(case)
}

// D12: another container rebases the lapped branch onto the moved
// target and force-pushes it; this container fetches and resets. The
// old tip is still readable here, so the lap compares as D3: one
// record, `diff_base=record`, nothing run.
fn case_d12(case: &Case) -> Outcome {
    rebased_onto_lapped_target(case)
}

// D9: a branch name is reused for unrelated history. The new `topic`
// shares a name, not a tree, with the one lapped before: `ran` is the
// units whose inputs differ from every receipted state, `f-b` alone.
fn case_d9(case: &Case) -> Outcome {
    branch_name_reused(case)
}

// D13: a target moved 100 times, then one rebase onto it, one lap
// each. Every branch lap compares as D3 and mints nothing.
fn case_d13(case: &Case) -> Outcome {
    rebased_a_hundred_times(case)
}

// D6: a rebase leaves every patch and message unchanged. The commit
// units (`commit check`'s per-commit receipts) are keyed by patch
// identity, so the replayed commits are held: `C` runs 0.
fn case_d6(case: &Case) -> Outcome {
    rebase_keeps_patches(case)
}

// D11: commits are dropped, reordered, then squashed. A commit whose
// patch and message a receipt already holds is not judged again;
// only the squash, a new patch under a new message, is.
fn case_d11(case: &Case) -> Outcome {
    rewritten_history(case)
}

// A10: one unit reads `a` in one container and `b` in another.
fn case_a10(case: &Case) -> Outcome {
    reads_turn(case)
}

// G8: a file no test reads changes; nothing runs and nothing compiles.
fn case_g8(case: &Case) -> Outcome {
    unread_compiles_nothing(case)
}

// A9: every row declares itself unreceipted; a second lap runs all.
fn case_a9(case: &Case) -> Outcome {
    unreceipted_laps(case)
}

// A8: two containers lap one head at once, overlapping at `f-b`.
fn case_a8(case: &Case) -> Outcome {
    laps_at_once(case)
}

// B15: a receipt with no recorded reads cannot be written; every receipt a
// lap mints carries its reads.
fn case_b15(case: &Case) -> Outcome {
    receipt_without_reads(case)
}

/// B15: after a green lap, every receipt row in the lap's store carries a
/// `reads` line, and the store itself refuses a step receipt written without
/// one while it takes the same body with one.
fn receipt_without_reads(case: &Case) -> Outcome {
    use batten_facts::unit_store::{READS_LINE, STEP, open};
    let (dir, ledger) = fixture(&own(case, ""));
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, 0);
    let units = open(&dir.join(".git").join("batten-records").join("units.redb"))
        .expect("open the lap's store");
    let rows = units.scan(STEP).expect("the receipt rows");
    // RECEIPT ROWS ONLY: the table's other families (a pending key) are not
    // receipts, and their address carries no verdict.
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|row| row.key.ends_with(b"\0pass") || row.key.ends_with(b"\0fail"))
        .collect();
    let unread = rows
        .iter()
        .filter(|row| {
            !String::from_utf8_lossy(&row.value)
                .lines()
                .any(|line| line.starts_with(READS_LINE))
        })
        .count();
    let body = "2026-12-06T00:00:00Z 5ms seeded\n";
    let refused = units.put(STEP, b"f-a\0seeded\0pass", body.as_bytes(), "-");
    let taken = units.put(
        STEP,
        b"f-a\0seeded\0pass",
        format!("{body}{READS_LINE}declared\n").as_bytes(),
        "-",
    );
    if rows.is_empty() || unread != 0 || refused.is_ok() || taken.is_err() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C10: the host triple changes. The engine's own triple is no part of any
// key (the unit test `the_engine_host_is_no_part_of_a_key`), so only a step
// that declares the host, as `f-a` does through its tool line, runs.
fn case_c10(case: &Case) -> Outcome {
    let (dir, ledger, value) = tooled(case);
    // ANOTHER HOST: the engine's triple, which scopes its records, and the
    // triple `f-a` declares through its tool line, both move.
    let triple = "aarch64-unknown-linux-gnu";
    std::fs::write(&value, format!("host: {triple}\n")).expect("move the host");
    let from = ran(&ledger, 0).len();
    let out = lap_env(
        &dir,
        "C10",
        None,
        &[(batten::step::HOST_OVERRIDE_ENV, triple)],
    );
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// A9b: a receipted step recorded a run cheaper than its key; the build's
// cost gate fails, and passes once the row says why it takes no receipt.
fn case_a9b(case: &Case) -> Outcome {
    cheaper_than_keyed(case)
}

/// A9b: `batten step costs` over a store seeded with recorded costs, no lap
/// run, so no clock decides it. `f-a` recorded a 5 ms run under a 50 ms key
/// and `f-b` the reverse: the gate exits 2 naming `f-a` alone. Once `f-a`'s
/// row declares `unreceipted`, it exits 0.
fn cheaper_than_keyed(case: &Case) -> Outcome {
    use batten_facts::unit_store::{STEP, open};
    let (dir, _) = fixture(&own(case, ""));
    let records = dir.join(".git").join("batten-records");
    std::fs::create_dir_all(&records).expect("the records directory");
    let units = open(&records.join("units.redb")).expect("open the store");
    for (step, run, key) in [("f-a", 5, 50), ("f-b", 50, 5)] {
        units
            .put(
                STEP,
                format!("{step}\0seeded\0pass").as_bytes(),
                format!("2026-12-06T00:00:00Z {run}ms seeded\nkeyed {key}ms\nreads declared\n")
                    .as_bytes(),
                "-",
            )
            .expect("seed a receipt");
    }
    drop(units);
    let costs = |dir: &Path| {
        let out = common::batten()
            .args(["step", "costs"])
            .current_dir(dir)
            .streamed_output()
            .expect("run step costs");
        (out.status.code(), stdout(&out))
    };
    let mut outcome = Outcome {
        counters: BTreeMap::new(),
        broken: BTreeSet::new(),
    };
    let (code, said) = costs(&dir);
    if code != Some(2) || said.lines().collect::<Vec<_>>() != ["cheaper f-a"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(
        &dir,
        "batten.toml",
        &config.replacen(
            "id = \"f-a\"\n",
            "id = \"f-a\"\nunreceipted = \"runs faster than it keys\"\n",
            1,
        ),
    );
    if costs(&dir).0 != Some(0) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// A0b: a lap stopped with `f-b` receipted and its record still open.
fn case_a0b(case: &Case) -> Outcome {
    record_left_open(case)
}

/// A0b: a green lap at H, then a change to `b.txt` at H2, lapped and stopped at
/// the engine's `receipt-close` point inside `f-b`, the one unit that runs:
/// its receipt is durable and its record at H2 lists it open. The lap again
/// runs nothing and keys only that open unit; the lap after it is A1.
#[cfg(target_os = "linux")]
fn record_left_open(case: &Case) -> Outcome {
    use batten_facts::stop::{GO, REPORT, STOP};
    let (dir, ledger) = fixture(&own(case, ""));
    let green = lap(&dir, &case.id);
    assert!(green.status.success(), "{}", stderr(&green));
    commit_file(&dir, UNITS[1].file, "an edit\n");
    let root = common::scratch(&format!("{}-fifos", own(case, "")));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_at, go_at) = (report.display().to_string(), go.display().to_string());
    let mut child = lap_held(
        &dir,
        &case.id,
        ("none", false),
        (&report, &go),
        None,
        None,
        &[(STOP, "receipt-close"), (REPORT, &report_at), (GO, &go_at)],
    );
    let pid = std::fs::read_to_string(&report).expect("the held step reports");
    let pid = rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid");
    let pidfd = rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
        .expect("a pidfd on the held step");
    rustix::process::kill_process(pid, rustix::process::Signal::KILL)
        .expect("SIGKILL the held step");
    common::await_gone_fd(&pidfd);
    let _ = child.kill();
    child.wait().expect("reap the lap");
    let from = ran(&ledger, 0).len();
    let again = lap(&dir, &case.id);
    let mut outcome = measure(&again, &ledger, from);
    let after = lap(&dir, &case.id);
    if !again.status.success()
        || engine_counters(&again).get("keys").map(String::as_str) != Some("1")
        || !after.status.success()
        || !ran(&ledger, from).is_empty()
        || engine_counters(&after)
            .get("keys")
            .is_some_and(|keys| keys != "0")
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`record_left_open`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn record_left_open(_: &Case) -> Outcome {
    unreachable!("record_left_open holds a unix process boundary")
}

// D14: an old container's local target ref is stale. Its lap reads
// the same counters as a fresh container's on the same branch head.
fn case_d14(case: &Case) -> Outcome {
    stale_target_ref(case)
}

/// D9: `topic` is lapped with `b.txt` changed, deleted, and cut again from
/// `main` with a different `b.txt`. The old branch's record shares the name
/// and not the tree, so it must not answer the new one (I8): the lap runs
/// `f-b`, whose input matches no receipt, and never `f-a`, which matches.
fn branch_name_reused(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    commit_file(&dir, "b.txt", "topic\n");
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    common::git_in(&dir, &["branch", "-qD", "topic"]);
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    commit_file(&dir, "b.txt", "unrelated\n");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    if !out.status.success() || ran(&ledger, from) != ["f-b"] {
        outcome.broken.insert(String::from("ran"));
    }
    outcome
}

/// D6: two commits on `topic` are judged by `commit check`, the target moves,
/// and `topic` is rebased onto it with every patch and message unchanged.
/// The second check judges none and holds both: `C` runs 0, read from the
/// verb's own `judged <J> of <N>, <H> held` line.
fn rebase_keeps_patches(case: &Case) -> Outcome {
    let (dir, _) = fixture(&own(case, ""));
    commit_policy(&dir);
    let check = |dir: &Path| {
        let out = common::batten()
            .current_dir(dir)
            .args(["commit", "check", "main..HEAD"])
            .output()
            .expect("run batten commit check");
        (out.status.success(), stderr(&out))
    };
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    for (path, message) in [("b.txt", "feat: one"), ("c.txt", "feat: two")] {
        common::write(&dir, path, "topic\n");
        common::git_in(&dir, &["add", "-A"]);
        common::git_in(&dir, &["commit", "-qm", message]);
    }
    let (judged, said) = check(&dir);
    assert!(judged && said.contains("judged 2 of 2, 0 held"), "{said}");
    common::git_in(&dir, &["checkout", "-q", "main"]);
    commit_file(&dir, "a.txt", "moved\n");
    common::git_in(&dir, &["checkout", "-q", "topic"]);
    common::git_in(&dir, &["rebase", "-q", "main"]);
    let (passed, said) = check(&dir);
    let held = said.contains("judged 0 of 2, 2 held");
    let judged = said
        .split("judged ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("?");
    let mut counters = BTreeMap::new();
    counters.insert(String::from("ran"), judged.to_owned());
    let mut broken = BTreeSet::new();
    if !passed || !held {
        broken.insert(String::from("behaviour"));
    }
    Outcome { counters, broken }
}

/// D14: one container is cut while the target is at H. The target then moves
/// on the origin at a path no unit reads, and a fresh container is cut. Each
/// laps the same `topic` head, so the stale one's `origin/main` alone
/// differs. The counters the lap compares are equal.
///
/// The declared `rpc` is [`TARGET_FETCH_ATTEMPTS`]: the stale container makes
/// at most that many requests beyond the fresh one's, its fetch of the
/// target, and never more.
fn stale_target_ref(case: &Case) -> Outcome {
    let pool = Pool::new(&case.id.to_lowercase());
    let tag = format!("{}-{}", case.id, std::process::id());
    // THE TARGET'S REQUESTS, NOT THE STORE'S: the host serves the origin and
    // the state store both, and a pull or publish moves a varying number of
    // store rows, so all its traffic is no attempt count. The origin's
    // requests are the target fetch the row bounds.
    let origin = |host: &crate::common::state_host::Host| {
        let path = crate::receipt_publish::ORIGIN_PATH;
        host.requests()
            .iter()
            .filter(|target| target.contains(path))
            .count() as u64
    };
    let lap_in = |(dir, state): (&Path, &Path)| {
        let rpc = origin(&pool.host);
        let out = lap_wired(dir, &tag, (&pool.host, state), &["land", "verify"]);
        (out, origin(&pool.host) - rpc)
    };
    let head = common::git_in(&pool.one, &["rev-parse", "HEAD"]);
    let (stale, stale_state) = pool.container();
    commit_file(&pool.one, "unread.txt", "the target moved\n");
    push_to_origin(&pool, &pool.one, "HEAD:main");
    let (fresh, fresh_state) = pool.container();
    // A THIRD CONTAINER LAPS THE SAME CHANGE FIRST, so the stale and fresh
    // laps read one store: without it the first to lap publishes and the
    // second hits on it, which is order, not staleness.
    let (seed, seed_state) = pool.container();
    common::git_in(&seed, &["checkout", "-q", "-b", "topic", &head]);
    commit_file(&seed, UNITS[0].file, "topic\n");
    let (seeded, _) = lap_in((&seed, &seed_state));
    assert!(seeded.status.success(), "{}", stderr(&seeded));
    // ONE `topic` COMMIT FOR ALL THREE: each container committing the change
    // itself minted a commit id that matched the seed's only within the same
    // second, so a same-commit hit came and went with the clock. The fetch
    // names `topic` alone, so the stale container's `origin/main` stays stale.
    push_to_origin(&pool, &seed, "HEAD:topic");
    let mut measured = Vec::new();
    for (dir, state) in [(&stale, &stale_state), (&fresh, &fresh_state)] {
        with_origin(&pool, dir, &["fetch", "-q", "origin", "topic"]);
        common::git_in(dir, &["checkout", "-q", "-b", "topic", "FETCH_HEAD"]);
        let from = ran(&pool.ledger, 0).len();
        let (out, rpc) = lap_in((dir, state));
        measured.push((measure(&out, &pool.ledger, from), rpc, out.status.success()));
    }
    let (fresh_outcome, fresh_rpc, fresh_ok) = measured.pop().expect("the fresh lap");
    let (mut outcome, stale_rpc, stale_ok) = measured.pop().expect("the stale lap");
    let compared = ["ran", "keys", "diffs", "diff_base"];
    let differs = compared
        .iter()
        .any(|name| outcome.counters.get(*name) != fresh_outcome.counters.get(*name));
    if !stale_ok || !fresh_ok || differs {
        // THE FRESH SIDE RIDES THE VERDICT, so a difference is read, not hunted.
        for name in compared {
            if let Some(value) = fresh_outcome.counters.get(name) {
                outcome
                    .counters
                    .insert(format!("fresh_{name}"), value.clone());
            }
        }
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
        .counters
        .insert(String::from("rpc"), stale_rpc.to_string());
    if stale_rpc > fresh_rpc + TARGET_FETCH_ATTEMPTS {
        outcome.broken.insert(String::from("rpc"));
    }
    outcome
}

/// D14's declared `rpc`: the requests a stale container may make beyond a
/// fresh one's on the same head, its one fetch of the moved target. A count
/// of attempts, never a clock (the case author's ruling, 6 Dec).
const TARGET_FETCH_ATTEMPTS: u64 = 1;

/// A `[commit]` subject convention committed on `dir`'s current branch:
/// `commit check` refuses to judge without one (no subject to judge by).
fn commit_policy(dir: &Path) {
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    common::write(
        dir,
        "batten.toml",
        &format!(
            "{config}\n[commit]\nsubject_pattern = \"^(feat|fix|chore)(\\\\(.+\\\\))?!?: .+\"\n"
        ),
    );
    common::git_in(dir, &["add", "-A"]);
    common::git_in(dir, &["commit", "-qm", "chore: a commit convention"]);
}

/// `git push origin <refspec>` from `dir` to `pool`'s loopback origin, whose
/// certificate only its own CA vouches for: the push carries it, as every
/// wired lap does.
fn push_to_origin(pool: &Pool, dir: &Path, refspec: &str) {
    with_origin(pool, dir, &["push", "-q", "origin", refspec]);
}

/// `git <args>` in `dir` against `pool`'s loopback origin, carrying the CA
/// its certificate needs; panics, naming `args`, where git fails.
fn with_origin(pool: &Pool, dir: &Path, args: &[&str]) {
    let ran = common::git_command(dir, args)
        .env("GIT_SSL_CAINFO", &pool.host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .streamed_output()
        .expect("run git against the origin");
    assert!(
        ran.status.success(),
        "git {args:?} against the origin: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// The count `commit check main..HEAD` judged in `dir`, from its own
/// `judged <J> of <N>, <H> held` line, or `None` when it failed or said none.
fn commits_judged(dir: &Path) -> Option<usize> {
    let out = common::batten()
        .current_dir(dir)
        .args(["commit", "check", "main..HEAD"])
        .output()
        .expect("run batten commit check");
    let said = stderr(&out);
    let judged = said.split("judged ").nth(1)?.split_whitespace().next()?;
    out.status.success().then(|| judged.parse().ok()).flatten()
}

/// D11: three commits on `topic` are judged. Then the first is dropped and
/// the other two replayed in reverse order, each patch and message intact:
/// none is judged. Then those two are squashed under a new message: the one
/// new commit is judged, and nothing else.
fn rewritten_history(case: &Case) -> Outcome {
    let (dir, _) = fixture(&own(case, ""));
    commit_policy(&dir);
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    let mut commits = Vec::new();
    for (path, message) in [
        ("b.txt", "feat: one"),
        ("c.txt", "feat: two"),
        ("d.txt", "feat: three"),
    ] {
        common::write(&dir, path, "topic\n");
        common::git_in(&dir, &["add", "-A"]);
        common::git_in(&dir, &["commit", "-qm", message]);
        commits.push(common::git_in(&dir, &["rev-parse", "HEAD"]));
    }
    assert_eq!(commits_judged(&dir), Some(3), "the first check judges all");
    common::git_in(&dir, &["reset", "-q", "--hard", "main"]);
    common::git_in(&dir, &["cherry-pick", &commits[2], &commits[1]]);
    let reordered = commits_judged(&dir);
    common::git_in(&dir, &["reset", "-q", "--soft", "HEAD~2"]);
    common::git_in(&dir, &["commit", "-qm", "feat: squashed"]);
    let squashed = commits_judged(&dir);
    let mut counters = BTreeMap::new();
    counters.insert(
        String::from("ran"),
        squashed.map_or_else(|| String::from("?"), |n| n.to_string()),
    );
    let mut broken = BTreeSet::new();
    if reordered != Some(0) || squashed != Some(1) {
        broken.insert(String::from("ran"));
    }
    Outcome { counters, broken }
}

/// D13's target moves made by one fast-import, before any round.
const D13_IMPORTED: usize = 100 - D13_ROUNDS;

/// D13's rebase-and-lap rounds. One: `topic`'s first lap already leaves its
/// record on the tip the rebase orphans, and a second round meets the same.
const D13_ROUNDS: usize = 1;

/// D13: `topic` is lapped, then the target moves 100 times: [`D13_IMPORTED`]
/// commits at once, then [`D13_ROUNDS`] times it moves (`a.txt`), is lapped,
/// and `topic` is rebased onto it and lapped. Each branch lap is D3:
/// `diff_base=record`, nothing run, and the store's receipt rows after it are
/// the rows before it, so the store grows only by what the target laps mint.
///
/// CONSTRUCTED, NOT REPEATED (CLOUD-2904): a round's check is the same every
/// round, and what sets D13 apart from D3 is the target's depth under the
/// branch, which one fast-import gives at no lap's cost.
fn rebased_a_hundred_times(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    common::git_in(
        &dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    commit_file(&dir, "b.txt", "topic\n");
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let receipts = || {
        batten_facts::unit_store::open(&store)
            .expect("open the lap's store")
            .scan_prefix(batten_facts::unit_store::STEP, b"")
            .expect("the receipt rows")
            .into_iter()
            .map(|row| row.key)
            // RECEIPTS, NOT SLOTS: a `step-passes#<commit>@<git dir>` row is a
            // per-commit pass slot, the engine's `unexported_receipts` reads a
            // key whose tail carries `@` as one, and a lap at a new head writes
            // one per step without minting anything.
            .filter(|key| {
                key.split(|byte| *byte == 0)
                    .nth(1)
                    .is_none_or(|tail| !tail.contains(&b'@'))
            })
            .collect::<BTreeSet<_>>()
    };
    let mut outcome = Outcome {
        counters: BTreeMap::new(),
        broken: BTreeSet::new(),
    };
    common::git_in(&dir, &["checkout", "-q", "main"]);
    history(&dir, D13_IMPORTED);
    for round in 0..D13_ROUNDS {
        common::git_in(&dir, &["checkout", "-q", "main"]);
        commit_file(&dir, "a.txt", &format!("moved {round}\n"));
        common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
        let target = lap(&dir, &case.id);
        assert!(target.status.success(), "{}", stderr(&target));
        common::git_in(&dir, &["checkout", "-q", "topic"]);
        common::git_in(&dir, &["rebase", "-q", "main"]);
        let before = receipts();
        let from = ran(&ledger, 0).len();
        let out = lap(&dir, &case.id);
        outcome = measure(&out, &ledger, from);
        let after = receipts();
        let base = outcome.counters.get("diff_base").cloned();
        let ran_now = ran(&ledger, from);
        if !out.status.success()
            || base.as_deref() != Some("record")
            || !ran_now.is_empty()
            || after != before
        {
            // THE ROUND AND THE ROW COUNTS RIDE THE VERDICT, so a broken D13
            // says where it broke without a print the suite forbids.
            outcome
                .counters
                .insert(String::from("round"), round.to_string());
            outcome.counters.insert(
                String::from("receipts"),
                format!("{}->{}", before.len(), after.len()),
            );
            outcome.broken.insert(String::from("behaviour"));
            break;
        }
    }
    outcome
}

/// A4: a green lap at H, then three more at H. An identical (key, verdict)
/// is never stored twice (I7): the receipt rows after the last lap are the
/// rows after the first, and the last lap runs nothing.
/// A8: no receipts at H; container one laps and is held inside `f-b`, its
/// `f-a` finished; container two laps H whole meanwhile; then one goes on.
/// In flight in both: `f-b` alone, so `ran` totals at most `|U| + 1`. A store
/// that publishes only at a lap's exit hands two nothing of one's `f-a`, and
/// the total is `2|U|`.
#[cfg(target_os = "linux")]
fn laps_at_once(case: &Case) -> Outcome {
    use std::io::Write as _;
    let pool = Pool::new("a8");
    let mark = format!("{}-{}", case.id, std::process::id());
    let root = common::scratch(&own(case, "-fifos"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (one, one_state) = pool.container();
    let mut held = lap_held(
        &one,
        &mark,
        ("f-b", false),
        (&report, &go),
        None,
        Some((&pool.host, &one_state)),
        &[],
    );
    std::fs::read_to_string(&report).expect("the held unit reports");
    let (two, two_state) = pool.container();
    let out = lap_wired(&two, &mark, (&pool.host, &two_state), &["land", "verify"]);
    writeln!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&go)
            .expect("open the FIFO")
    )
    .expect("release the held unit");
    let finished = held.wait().expect("reap the held lap");
    let mut outcome = measure(&out, &pool.ledger, 0);
    let total = ran(&pool.ledger, 0).len();
    outcome
        .counters
        .insert(String::from("ran"), total.to_string());
    if total > UNITS.len() + 1 {
        outcome.broken.insert(String::from("ran"));
    }
    if !finished.success() || !out.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`laps_at_once`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn laps_at_once(_: &Case) -> Outcome {
    unreachable!("laps_at_once holds a unix process boundary")
}

/// G8: a green lap at H, then a commit of a file no unit reads: the lap after
/// runs nothing, and `compiles`, counted through the shim as A1 counts it, is 0.
fn unread_compiles_nothing(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let compiles = ledger.with_file_name("compiles");
    let shim = rustc_shim(&ledger.with_file_name("shim-root"), &compiles);
    let first = lap_with(&dir, &case.id, Some(&shim));
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "unread.txt", "unread\n");
    let from = ran(&ledger, 0).len();
    let compiled_before = shim_lines(&compiles);
    let mut outcome = measure(&lap_with(&dir, &case.id, Some(&shim)), &ledger, from);
    outcome.counters.insert(
        String::from("compiles"),
        (shim_lines(&compiles) - compiled_before).to_string(),
    );
    outcome
}

/// A9: every row says why it takes no receipt. A second lap at the same head
/// runs every unit and mints and records nothing, and the lap prints the count
/// of unreceipted steps: one per row.
fn unreceipted_laps(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(
        &dir,
        "batten.toml",
        &config.replace(
            "group = \"lap\"\n",
            "group = \"lap\"\nunreceipted = \"runs faster than it keys\"\n",
        ),
    );
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    let printed = engine_counters(&out).get("unreceipted").cloned();
    if printed != Some(UNITS.len().to_string()) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// A10: at one head, [`TURNER`] reads `a` in container one and `b` in
/// container two. One is held after its read and before its receipt; two laps
/// whole and publishes; then one goes on and publishes last. The union is
/// recorded: a third container that pulls runs nothing (A1), and a change to
/// `b`, which the last-published run never read, runs the unit.
#[cfg(target_os = "linux")]
fn reads_turn(case: &Case) -> Outcome {
    use std::io::Write as _;
    let pool = Pool::new("a10");
    let config = std::fs::read_to_string(pool.one.join("batten.toml")).expect("the config");
    commit_file(
        &pool.one,
        "batten.toml",
        &format!("{config}{}", unit_row(&TURNER, &pool.ledger)),
    );
    pushed(&pool, &pool.one, "HEAD:refs/heads/work");
    let mark = format!("{}-{}", case.id, std::process::id());
    let root = common::scratch(&own(case, "-fifos"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (one, one_state) = pool.container();
    let mut held = lap_held(
        &one,
        &mark,
        (TURNER.step, true),
        (&report, &go),
        None,
        Some((&pool.host, &one_state)),
        &[],
    );
    std::fs::read_to_string(&report).expect("the held unit reports");
    let sentinel = pool.ledger.with_file_name(TURN_SENTINEL);
    std::fs::write(&sentinel, "").expect("turn the unit");
    let (two, two_state) = pool.container();
    let second = lap_wired(&two, &mark, (&pool.host, &two_state), &["land", "verify"]);
    assert!(second.status.success(), "{}", stderr(&second));
    writeln!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&go)
            .expect("open the FIFO")
    )
    .expect("release the held unit");
    assert!(
        held.wait().expect("reap the held lap").success(),
        "the held lap is green"
    );
    std::fs::remove_file(&sentinel).expect("turn the unit back");
    let (three, three_state) = pool.container();
    let pulled = lap_wired(
        &three,
        &mark,
        (&pool.host, &three_state),
        &["receipt", "pull"],
    );
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&pool.ledger, 0).len();
    let third = lap_wired(
        &three,
        &mark,
        (&pool.host, &three_state),
        &["land", "verify"],
    );
    let mut outcome = measure(&third, &pool.ledger, from);
    commit_file(&three, "b.txt", "b moved\n");
    let then = ran(&pool.ledger, 0).len();
    let after = lap_wired(
        &three,
        &mark,
        (&pool.host, &three_state),
        &["land", "verify"],
    );
    if !after.status.success()
        || !ran(&pool.ledger, then)
            .iter()
            .any(|step| step == TURNER.step)
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`reads_turn`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn reads_turn(_: &Case) -> Outcome {
    unreachable!("reads_turn holds a unix process boundary")
}

fn laps_again(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let receipts = || {
        batten_facts::unit_store::open(&store)
            .expect("open the lap's store")
            .scan_prefix(batten_facts::unit_store::STEP, b"")
            .expect("the receipt rows")
            .into_iter()
            .map(|row| row.key)
            .collect::<BTreeSet<_>>()
    };
    let before = receipts();
    for _ in 0..2 {
        let again = lap(&dir, &case.id);
        assert!(again.status.success(), "{}", stderr(&again));
    }
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    if receipts() != before || !ran(&ledger, from).is_empty() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// The variables a lap on scheme `v + raise` runs under (a debug engine's
/// [`batten::step::SCHEME_RAISE_ENV`]).
fn raised(raise: &str) -> [(&'static str, &str); 1] {
    [(batten::step::SCHEME_RAISE_ENV, raise)]
}

/// C8: a green lap at H, then a lap on the next scheme: no key carries over,
/// so every unit of every step runs.
fn scheme_raised(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let from = ran(&ledger, 0).len();
    let out = lap_env(&dir, &case.id, None, &raised("1"));
    let mut outcome = measure(&out, &ledger, from);
    if ran(&ledger, from).len() != UNITS.len() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// C13: laps on scheme v, then v + 1, then v again, at one head and one
/// store. The third lap runs nothing, and nothing the v + 1 lap stored is
/// gone after it: the store holds at least what it held.
fn schemes_in_turn(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let next = lap_env(&dir, &case.id, None, &raised("1"));
    assert!(next.status.success(), "{}", stderr(&next));
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let held = || {
        batten_facts::unit_store::open(&store)
            .expect("open the lap's store")
            .stored_bytes()
            .expect("the store's size")
    };
    let before = held();
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, &case.id), &ledger, from);
    if held() < before {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// A3b: a green lap at H on engine N, then N+1 (a rebuilt engine of the same
/// scheme), then N again, all in one container. The third lap runs nothing,
/// and the local store survived both switches. `rpc` is A1's: an unwired lap
/// reaches no store host, so neither lap makes a request.
#[cfg(target_os = "linux")]
fn engines_in_turn(case: &Case) -> Outcome {
    let pool = Pool::new(&case.id.to_lowercase());
    let (dir, state) = pool.container();
    let tag = format!("{}-{}", case.id, std::process::id());
    let verify = ["land", "verify"];
    let lap_in = |(dir, state): (&Path, &Path), envs: &[(&str, &str)]| {
        let rpc = pool.host.traffic().rpc;
        let seen = pool.host.requests().len();
        let out = lap_wired_env(dir, &tag, (&pool.host, state), &verify, envs);
        let made: Vec<String> = pool.host.requests()[seen..]
            .iter()
            .map(ToOwned::to_owned)
            .collect();
        (out, (pool.host.traffic().rpc - rpc, made))
    };
    // A1'S TRAFFIC, the bound: another container of the pool laps twice.
    let (a1_dir, a1_state) = pool.container();
    let (seed, _) = lap_in((&a1_dir, &a1_state), &[]);
    assert!(seed.status.success(), "{}", stderr(&seed));
    let (a1_out, (a1_rpc, a1_made)) = lap_in((&a1_dir, &a1_state), &[]);
    let a1_said: String = stderr(&a1_out)
        .lines()
        .filter(|line| line.contains("receipt") || line.contains("record_listings"))
        .collect::<Vec<_>>()
        .join(" | ");
    let here = |envs: &[(&str, &str)]| lap_in((&dir, &state), envs);
    let (first, _) = here(&[]);
    assert!(first.status.success(), "{}", stderr(&first));
    let engine = rebuilt_engine(&common::scratch(&own(case, "-engine")));
    let rebuilt = format!("{} step graph run lap", engine.display());
    let (other, _) = here(&[("LAND_VERIFY", &rebuilt)]);
    assert!(other.status.success(), "{}", stderr(&other));
    let from = ran(&pool.ledger, 0).len();
    let refs = |dir: &Path| -> BTreeMap<String, String> {
        common::git_in(dir, &["for-each-ref", "--format=%(refname) %(objectname)"])
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(name, id)| (name.to_owned(), id.to_owned()))
            .collect()
    };
    let refs_before = refs(&pool.state_git);
    let (out, (rpc, made)) = here(&[]);
    let mut outcome = measure(&out, &pool.ledger, from);
    outcome
        .counters
        .insert(String::from("rpc"), rpc.to_string());
    outcome
        .counters
        .insert(String::from("a1_rpc"), a1_rpc.to_string());
    let store = dir.join(".git").join("batten-records").join("units.redb");
    if rpc != a1_rpc || !store.is_file() {
        outcome.broken.insert(String::from("behaviour"));
        outcome.counters.insert(
            String::from("requests"),
            format!("{made:?} vs A1 {a1_made:?}"),
        );
        outcome.counters.insert(String::from("a1_said"), a1_said);
        outcome.counters.insert(
            String::from("said"),
            stderr(&out)
                .lines()
                .filter(|line| line.contains("receipt") || line.contains("record_listings"))
                .collect::<Vec<_>>()
                .join(" | "),
        );
        let touched: Vec<String> = refs(&pool.state_git)
            .into_iter()
            .filter(|(name, id)| refs_before.get(name) != Some(id))
            .map(|(name, id)| {
                let files = refs_before.get(&name).map_or_else(
                    || String::from("new"),
                    |old| common::git_in(&pool.state_git, &["diff", "--name-only", old, &id]),
                );
                format!("{name}: {}", files.lines().collect::<Vec<_>>().join(","))
            })
            .collect();
        outcome
            .counters
            .insert(String::from("touched"), touched.join(" | "));
        outcome.counters.insert(
            String::from("published"),
            stderr(&out)
                .lines()
                .filter(|line| line.contains("receipt publish") || line.contains("unpushed="))
                .collect::<Vec<_>>()
                .join(" | "),
        );
    }
    outcome
}

/// [`engines_in_turn`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn engines_in_turn(_: &Case) -> Outcome {
    unreachable!("engines_in_turn holds a unix process boundary")
}

/// The steps and the history an F case runs at: the document's 79 and 2,000.
const SCALE_STEPS: usize = 79;
const SCALE_COMMITS: usize = 2_000;

/// [`UNITS`]' rows at `dir` extended to [`SCALE_STEPS`], each running `f-a`'s
/// program over a file of its own, then [`SCALE_COMMITS`] commits of history
/// on top, written by one `git fast-import`.
fn scale_into(dir: &Path, ledger: &Path) {
    let template = unit_row(&UNITS[0], ledger);
    let inputs = format!("inputs = [\"{}\"]", input_of(UNITS[0].file));
    assert!(
        template.contains(&inputs),
        "the template row's inputs: {template}"
    );
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let mut rows = String::new();
    for index in 0..SCALE_STEPS - UNITS.len() {
        let file = format!("s/{index}.txt");
        common::write(dir, &file, &format!("{file}\n"));
        rows.push_str(
            &template
                .replacen("id = \"f-a\"", &format!("id = \"s-{index}\""), 1)
                .replacen(&inputs, &format!("inputs = [\"{}\"]", input_of(&file)), 1)
                .replacen(
                    "\"--exact\"",
                    &format!("\"{FILE_FILTER}{file}\", \"--exact\""),
                    1,
                ),
        );
    }
    commit_file(dir, "batten.toml", &format!("{config}{rows}"));
    history(dir, SCALE_COMMITS);
}

/// `count` commits on the current branch, each touching only `history.txt`,
/// in one `git fast-import` rather than a spawn per commit.
fn history(dir: &Path, count: usize) {
    use std::fmt::Write as _;
    // THE CURRENT BRANCH, AS DOCUMENTED, not `main`: a pooled container laps
    // on a branch of its own.
    let branch = common::git_in(dir, &["symbolic-ref", "--short", "HEAD"])
        .trim()
        .to_owned();
    let mut stream = String::new();
    for index in 0..count {
        let body = format!("{index}\n");
        let message = format!("history {index}\n");
        let _ = write!(
            stream,
            "commit refs/heads/{branch}\ncommitter c <c@example.com> {} +0000\n\
             data {}\n{message}{}M 100644 inline history.txt\ndata {}\n{body}\n",
            1_700_000_000 + index,
            message.len(),
            if index == 0 {
                format!("from refs/heads/{branch}^0\n")
            } else {
                String::new()
            },
            body.len(),
        );
    }
    let path = dir.join(".git").join("history.stream");
    std::fs::write(&path, stream).expect("write the history stream");
    {
        use batten::capture::Streamed as _;
        let imported = common::git_command(dir, &["fast-import", "--quiet"])
            .stdin(std::fs::File::open(&path).expect("open the history stream"))
            .streamed_output()
            .expect("run git fast-import");
        assert!(imported.status.success(), "{}", stderr(&imported));
    }
    std::fs::remove_file(&path).unwrap_or_default();
    common::git_in(dir, &["reset", "-q", "--hard", &branch]);
}

/// An F case: [`scale_into`], one green lap, `change`, a second lap, its
/// counters compared with every counter `like`'s expectation states.
/// `compiles` is counted through the shim, as A1 counts it.
///
/// WIRED, AS A1 IS: `like`'s expectation states `pushed`, which only a store
/// can answer, so an unwired lap left it unmeasured and failed the case.
fn at_scale(case: &Case, like: &str, change: impl FnOnce(&Path)) -> Outcome {
    let mut outcome = wired_again(&own(case, ""), scale_into, change);
    if !states_hold(&outcome, &[like]) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// The receipts and step records F4's store holds before its laps, over
/// [`SEED_BRANCHES`] branches.
const SEED_ROWS: usize = 1_000_000;
const SEED_BRANCHES: usize = 10_000;

/// F4's store: [`SEED_ROWS`] receipts and as many step records in the
/// fixture's own unit store, tagged across [`SEED_BRANCHES`] branches, one
/// transaction per branch and table. Keys are 16 bytes no lap computes.
/// THE SEEDING IS BUILT ONCE AND KEPT ACROSS RUNS (CLOUD-3043): one test per
/// case means one process per case, so a per-process template paid the full
/// million-row seed on every run. The template lives in `target/conformance-seed`,
/// beside the scratch parent so no run's reap takes it, named by the seed's parameters and a digest of the store's
/// own source, so a change to either builds a new one. It is written to a
/// unique path and renamed into place, so two builders never leave a torn
/// file and the loser's copy is discarded. The case measures the lap's
/// counters over the seeded store, never the seeding.
fn seed_store(dir: &Path) {
    static TEMPLATE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        use std::hash::{Hash as _, Hasher as _};
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        include_str!("../../../batten-facts/src/unit_store.rs").hash(&mut digest);
        let root = common::scratch_parent()
            .parent()
            .expect("the target directory")
            .join("conformance-seed");
        std::fs::create_dir_all(&root).expect("the templates' directory");
        let path = root.join(format!(
            "units-{SEED_ROWS}-{SEED_BRANCHES}-imported-{:016x}.redb",
            digest.finish()
        ));
        if !path.is_file() {
            let building = root.join(format!("building-{}.redb", std::process::id()));
            std::fs::remove_file(&building).unwrap_or_default();
            seed_into(&building);
            std::fs::rename(&building, &path).expect("publish the template");
            // ONE TEMPLATE KEPT: a store edit names a new one, and the old
            // file, 130 MB, would otherwise stay on disk for good.
            for stale in std::fs::read_dir(&root).into_iter().flatten().flatten() {
                let finished = stale.file_name().to_string_lossy().starts_with("units-");
                if finished && stale.path() != path {
                    std::fs::remove_file(stale.path()).unwrap_or_default();
                }
            }
        }
        path
    });
    let target = batten::record::units_path(dir).expect("the fixture's store path");
    std::fs::create_dir_all(target.parent().expect("the store's directory"))
        .expect("create the store's directory");
    std::fs::copy(template, &target).expect("copy the seeded store");
}

/// Writes [`seed_store`]'s rows into a fresh store at `path`: every branch's
/// receipts and step records, exported, and its group stamped as the
/// branch-by-branch puts left it (one stamp per table, in branch order).
///
/// THREE TRANSACTIONS, NOT FORTY THOUSAND (CLOUD-2904): a put per branch and
/// table, then a mark, each an `Immediate` commit, never finished inside a
/// case's bound, so the template this exists to keep was never kept and every
/// run reseeded. `import` is the store's own path for exported rows, groups
/// included, and writes one chunk in one commit.
fn seed_into(path: &Path) {
    use batten_facts::unit_store::{GROUP, NO_ORIGIN, Row, STEP, STEP_AT_COMMIT, encode_row, open};
    let units = open(path).expect("open the template store");
    let per = SEED_ROWS / SEED_BRANCHES;
    let row = |key: Vec<u8>, value: Vec<u8>, commit: &str, step: &str, branch: &str| Row {
        key,
        value,
        commit: commit.to_owned(),
        sealed: false,
        exported: true,
        step: step.to_owned(),
        branch: branch.to_owned(),
        minter: NO_ORIGIN.to_owned(),
    };
    for table in [STEP, STEP_AT_COMMIT] {
        let mut chunk = Vec::new();
        for branch in 0..SEED_BRANCHES {
            let name = format!("seed/{branch}");
            for index in 0..per {
                let mut key = [0_u8; 16];
                key[..8].copy_from_slice(&(branch as u64).to_be_bytes());
                key[8..].copy_from_slice(&(index as u64).to_be_bytes());
                chunk.extend(encode_row(&row(
                    key.to_vec(),
                    b"seeded".to_vec(),
                    "seed",
                    "seed",
                    &name,
                )));
            }
        }
        units.import(table, &chunk).expect("seed the store");
    }
    let mut groups = Vec::new();
    for branch in 0..SEED_BRANCHES {
        let mut key = b"seed\0".to_vec();
        key.extend_from_slice(format!("seed/{branch}").as_bytes());
        let stamp = 2 * (branch as u64 + 1);
        groups.extend(encode_row(&row(
            key,
            stamp.to_le_bytes().to_vec(),
            NO_ORIGIN,
            NO_ORIGIN,
            NO_ORIGIN,
        )));
    }
    units
        .import(GROUP, &groups)
        .expect("stamp the seed's groups");
}

/// How far F3's store traffic may stand from B2's, in bytes either way: one
/// push round, independent of the unit count.
#[cfg(unix)]
const TRAFFIC_BOUND: u64 = 1024;

/// The units F3's journaled step holds: one test case each.
const JOURNALED_UNITS: usize = 300;

/// A journaled step over `units` cases written into `dir`: a crate whose
/// test `u<n>` reads `u/<n>.txt` and appends its name to `ledger`, and one
/// `journal = "nextest"` row declaring the crate and the unit files.
fn journaled_into(dir: &Path, ledger: &Path, units: usize) {
    use std::fmt::Write as _;
    // THE FIXTURE ROOT IS ITS OWN WORKSPACE (F3): `mutate cargo` reads the
    // workspace at the repository root, and with none there cargo walked up
    // out of the fixture to this repository's own and listed 31,540 mutants.
    // NO DEBUG INFO AND NO INCREMENTAL STATE (CLOUD-2904): the fixture's every
    // container builds the crate cold, and no case reads a symbol or rebuilds
    // it warm; the link of 300 tests' debug info was most of each build.
    common::write(
        dir,
        "Cargo.toml",
        "[workspace]\nmembers = [\"units\"]\nresolver = \"3\"\n\n\
         [profile.dev]\ndebug = 0\nincremental = false\n",
    );
    common::write(
        dir,
        "units/Cargo.toml",
        "[package]\nname = \"units\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    // CODE UNDER TEST, as a real crate has: with an empty library the seed
    // listed no mutant and sealed no case's reach, so nothing was ever held.
    common::write(
        dir,
        "units/src/lib.rs",
        "/// The text of unit `n`'s file.\n#[must_use]\npub fn read(n: usize) -> String {\n    std::fs::read_to_string(format!(\"u/{n}.txt\")).unwrap_or_default()\n}\n",
    );
    // THE PACKAGE IS THE INPUT AND THE BUILD IS ELSEWHERE, as every real row
    // has it (`crates/**`, `CARGO_TARGET_DIR` outside): built in `units/target`
    // the run wrote 185 files into its own input and the engine refused the
    // moved key, exit 2, with all 300 cases green. The lockfile is committed,
    // as a package's is, since cargo writes one on the first build; `.cargo`
    // is declared because cargo probes for its config there.
    common::write(dir, ".gitignore", "/target\n");
    common::write(
        dir,
        "Cargo.lock",
        "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"units\"\nversion = \"0.1.0\"\n",
    );
    let mut tests = String::from(
        "fn unit(n: usize) {\n    use std::io::Write as _;\n    assert!(!units::read(n).is_empty(), \"the unit reads its file\");\n    // F6'S HOLD: the named unit reports its pid on one FIFO and blocks on\n    // another, so a lap can be killed with every other unit passed and this\n    // one open.\n    if std::env::var(\"CONFORMANCE_HOLD_UNIT\").ok() == Some(n.to_string()) {\n        if let (Some(report), Some(go)) = (std::env::var_os(\"CONFORMANCE_REPORT\"), std::env::var_os(\"CONFORMANCE_GO\")) {\n            let _ = std::fs::write(report, std::process::id().to_string());\n            let _ = std::fs::read_to_string(go);\n        }\n    }\n    // THE LEDGER IS THE HARNESS'S, set only by the step's own `env`: the\n    // reach seed runs these cases without it, and a unit that panicked there\n    // left every reach record red, so none was ever held (F3, 7 Dec).\n    let Some(ledger) = std::env::var_os(\"CONFORMANCE_LEDGER\") else { return };\n    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(ledger).expect(\"open the ledger\");\n    writeln!(file, \"u{n}\").expect(\"append to the ledger\");\n}\n",
    );
    for unit in 0..units {
        let _ = writeln!(tests, "#[test]\nfn u{unit}() {{ unit({unit}); }}");
        common::write(dir, &format!("units/u/{unit}.txt"), &format!("{unit}\n"));
    }
    common::write(dir, "units/tests/u.rs", &tests);
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    // F6'S SERIAL RUN IS DECLARED: a unit's child sees only its declared
    // variables (C6b), so an undeclared `NEXTEST_TEST_THREADS` never reached
    // nextest and the units ran in parallel. The lap was then killed with the
    // two before the held one still publishing (10 Dec: `u89 u88 u9 u87` in
    // the killed lap's capture, `u98,u99` re-run).
    let row = format!(
        "[[step]]\nid = \"f-u\"\ngroup = \"lap\"\njournal = \"nextest\"\n\
         run = [\"env\", \"CONFORMANCE_LEDGER={}\", \"CARGO_TARGET_DIR={}\", \"cargo\", \
         \"nextest\", \"run\", \"--manifest-path\", \"units/Cargo.toml\", \"--no-tests=fail\"]\n\
         inputs = [\"Cargo.toml\", \"Cargo.lock\", \"units\", \".cargo\"]\n\
         tools = [[\"cargo\", \"--version\"], [\"batten\", \"step\", \"env\", \
         \"--exclude\", \"CONFORMANCE_HOLD_UNIT\", \"--exclude\", \"CONFORMANCE_REPORT\", \
         \"--exclude\", \"CONFORMANCE_GO\", \"--exclude\", \"NEXTEST_TEST_THREADS\", \"--\", \
         \"RUST*\", \"CARGO_*\", \"CI\", \"CONFORMANCE_HOLD_UNIT\", \"CONFORMANCE_REPORT\", \
         \"CONFORMANCE_GO\", \"NEXTEST_TEST_THREADS\"]]\n\n",
        ledger.display(),
        dir.with_file_name("units-target").display()
    );
    // THE REACH SEED RUNS `mutate cargo` (F3): it refuses where no
    // cargo-mutants `[[provision]]` row is declared, as the toy crate's is.
    commit_file(
        dir,
        "batten.toml",
        &format!("{config}{row}{}", mutants_provision()),
    );
}

/// F3: a wired lap over [`journaled_into`]'s step at `units`, one unit
/// changed, held to B2's stated counters; and its store traffic held to the
/// same change at a tenth of the units: the same round trips (`rounds`), the
/// same kinds of published row (`rows`), and under one byte per added unit
/// read and written (`bytes_read`, `bytes_written`).
fn journaled_at(case: &Case, units: usize) -> Outcome {
    // THE TWO SIZES AT ONCE (CLOUD-2904): each is its own fixture, host and
    // store under its own suffix, so neither's traffic is the other's.
    let ((big, traffic), (small_outcome, small)) = std::thread::scope(|scope| {
        let small = scope.spawn(|| journaled_lap(case, units / 10, "-small"));
        let big = journaled_lap(case, units, "-big");
        (big, small.join().expect("the small lap"))
    });
    let mut outcome = big;
    outcome
        .counters
        .insert(String::from("bytes_read"), traffic.bytes_read.to_string());
    outcome.counters.insert(
        String::from("bytes_written"),
        traffic.bytes_written.to_string(),
    );
    outcome.counters.insert(
        String::from("small_pushed_rows"),
        small_outcome
            .counters
            .get("pushed_rows")
            .cloned()
            .unwrap_or_default(),
    );
    outcome.counters.insert(
        String::from("small_requests"),
        small_outcome
            .counters
            .get("requests")
            .cloned()
            .unwrap_or_default(),
    );
    outcome.counters.insert(
        String::from("small_bytes"),
        format!("read {} written {}", small.bytes_read, small.bytes_written),
    );
    // PROPORTIONAL, JUDGED ON WHAT IS DETERMINISTIC (9 Dec): the same change
    // at 10x the units (`cases.toml`'s Proportional property) makes the same
    // number of round trips and publishes the same kinds of row, and its
    // bytes grow by less than one per added unit. Wire bytes against a fixed
    // 1,024-byte allowance judged the drainer's timing, not the design, and
    // failed two runs in three; a per-unit cost of a byte fails this at any
    // size, and compression's few bytes do not.
    outcome
        .counters
        .insert(String::from("b2_bytes_read"), small.bytes_read.to_string());
    outcome.counters.insert(
        String::from("b2_bytes_written"),
        small.bytes_written.to_string(),
    );
    outcome.counters.insert(
        String::from("rpc"),
        format!("{} against {}", traffic.rpc, small.rpc),
    );
    if traffic.rpc != small.rpc {
        outcome.broken.insert(String::from("rounds"));
    }
    let kinds = |rows: Option<&String>| -> Vec<String> {
        let mut kinds: Vec<String> = rows
            .map_or_default(String::as_str)
            .split(" | ")
            .filter_map(|row| row.split_whitespace().nth(1))
            .filter_map(|path| path.split('/').next())
            .map(str::to_owned)
            .collect();
        kinds.sort();
        kinds
    };
    if kinds(outcome.counters.get("pushed_rows"))
        != kinds(small_outcome.counters.get("pushed_rows"))
    {
        outcome.broken.insert(String::from("rows"));
    }
    let slope = u64::try_from(units - units / 10).unwrap_or(u64::MAX);
    if traffic.bytes_read.abs_diff(small.bytes_read) >= slope {
        outcome.broken.insert(String::from("bytes_read"));
    }
    if traffic.bytes_written.abs_diff(small.bytes_written) >= slope {
        outcome.broken.insert(String::from("bytes_written"));
    }
    if !states_hold(&outcome, &["B2"]) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// One wired container over a journaled step of `units`: a green lap, unit
/// 0's file changed, a measured lap. Its outcome and the store traffic the
/// measured lap made.
/// Every blob the state repository's refs hold: `<ref> <path> <size>` per row.
fn state_rows(state_git: &Path) -> BTreeSet<String> {
    let refs = common::git_in(state_git, &["for-each-ref", "--format=%(refname)"]);
    refs.lines()
        .flat_map(|reference| {
            common::git_in(state_git, &["ls-tree", "-r", "-l", reference])
                .lines()
                .map(|line| {
                    let (meta, path) = line.split_once('\t').unwrap_or((line, ""));
                    let size = meta.split_whitespace().nth(3).unwrap_or("-");
                    format!("{reference} {path} {size}")
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn journaled_lap(
    case: &Case,
    units: usize,
    suffix: &str,
) -> (Outcome, crate::common::state_host::Traffic) {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, suffix);
    let state_git = state_repo(&name);
    let host = https_host(
        &name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_git.clone()),
        ],
    );
    let dir = wired_clone(&name, &host);
    let ledger = dir.with_file_name(format!("ledger-{}", case.id));
    journaled_into(&dir, &ledger, units);
    let state = common::scratch(&format!("{name}-state")).join("state");
    // ONE SEED, THE HARNESS'S, BETWEEN THE LAPS: a real `land lap` holds the
    // land singleton, so the seed its end requests defers until it is gone.
    // These laps are `land verify`, which holds none, and the engine's own
    // detached seed raced the measured lap (F3 read ran=1 and ran=300 on one
    // tree). Marked nested, a lap requests no seed of its own.
    let no_seed = [(batten::mutate::resume::SEED_ENV, "1")];
    let verify = ["land", "verify"];
    let first = lap_wired_env(&dir, &case.id, (&host, &state), &verify, &no_seed);
    assert!(
        first.status.success(),
        "{:?}\n{}{}",
        first.status.code(),
        stdout(&first),
        stderr(&first)
    );
    // THE SEED BETWEEN THE LAPS, as the loop has it: a passing journaled run
    // seeds the reach of the cases it passed once its lap releases the land
    // lock (`resume::request_seed`), and only a later lap can hold them.
    let seeded = crate::receipt_conformance_traced::seed_reach(&dir, &case.id, (&host, &state));
    assert!(
        seeded.status.success(),
        "the seed: {}{}",
        stdout(&seeded),
        stderr(&seeded)
    );
    // THE SEED'S COUNTS ARE NOT THE STAGE'S (#1276, 10 Dec): reported under
    // the stage it inherited, its mutants read as `ledger test:cargo
    // receipts=105 reused=103 run=2` in 14 laps that ran 12809 cases.
    let as_stage = crate::receipt_conformance_traced::seed_counts_as(&dir, "f-u");
    assert!(
        as_stage.is_empty(),
        "the seed reported as f-u: {as_stage:?}"
    );
    commit_file(&dir, "units/u/0.txt", "changed\n");
    let from = ran(&ledger, 0).len();
    let before = host.traffic();
    let requests_before = host.requests().len();
    let pushed_before = state_rows(&state_git);
    let out = lap_wired_env(&dir, &case.id, (&host, &state), &verify, &no_seed);
    let after = host.traffic();
    // EACH ROUND TRIP BY ITS TARGET (CLOUD-3114): a count of rounds that
    // differs between the two sizes names which service and repository the
    // extra ones went to, not only how many there were.
    let requests = host.requests();
    let traffic = crate::common::state_host::Traffic {
        rpc: after.rpc - before.rpc,
        bytes_read: after.bytes_read - before.bytes_read,
        bytes_written: after.bytes_written - before.bytes_written,
    };
    let mut outcome = measure(&out, &ledger, from);
    outcome.counters.insert(
        String::from("requests"),
        requests[requests_before.min(requests.len())..].join(" | "),
    );
    // WHAT THE MEASURED LAP PUSHED (F3's bytes_written): each path the state
    // repository gained or changed, with its size, so a write that grows with
    // the unit count names itself.
    let pushed: Vec<String> = state_rows(&state_git)
        .into_iter()
        .filter(|row| !pushed_before.contains(row))
        .collect();
    outcome
        .counters
        .insert(String::from("pushed_rows"), pushed.join(" | "));
    // WHERE THE SEED'S PASSES WENT (CLOUD-2959): what it keyed, and what the
    // measured lap's selection held of them.
    let note = |text: &str, needle: &str| {
        text.lines()
            .filter(|line| line.contains(needle))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    outcome.counters.insert(
        String::from("seed_keyed"),
        note(&format!("{}{}", stdout(&seeded), stderr(&seeded)), ""),
    );
    // THE STEP'S OWN STDERR IS BEHIND ITS HANDLE: its selection line is read
    // where the lap's graph line points.
    let captured: String = stderr(&out)
        .lines()
        .filter(|line| line.contains("step graph: ") && line.contains(" f-u "))
        .filter_map(|line| line.split("stderr:").nth(1))
        .filter_map(|rest| rest.split([',', ' ']).next())
        .filter_map(|handle| find_file(&state, &format!("stderr-{handle}")))
        .map(|file| std::fs::read_to_string(file).unwrap_or_default())
        .collect();
    outcome.counters.insert(
        String::from("selection"),
        note(
            &format!("{}{}{captured}", stdout(&out), stderr(&out)),
            "batten note",
        ),
    );
    (outcome, traffic)
}

/// G5's workspace written into `dir`: package `a`, package `b` depending on
/// it, and package `c` on its own, each with one test that calls its own
/// library and appends the package's name to `ledger`; one journaled row runs
/// the whole workspace.
fn packages_into(dir: &Path, ledger: &Path) {
    common::write(
        dir,
        "Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"3\"\n",
    );
    common::write(dir, ".gitignore", "/target\n");
    common::write(
        dir,
        "Cargo.lock",
        "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n\
         [[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n\
         [[package]]\nname = \"b\"\nversion = \"0.1.0\"\ndependencies = [\n \"a\",\n]\n\n\
         [[package]]\nname = \"c\"\nversion = \"0.1.0\"\n",
    );
    let package = |name: &str, deps: &str, body: &str| {
        common::write(
            dir,
            &format!("{name}/Cargo.toml"),
            &format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}"
            ),
        );
        common::write(dir, &format!("{name}/src/lib.rs"), body);
        common::write(
            dir,
            &format!("{name}/tests/t.rs"),
            &format!(
                "#[test]\nfn {name}_t() {{\n    use std::io::Write as _;\n    assert!({name}::value() > 0, \"the package answers\");\n    let Some(ledger) = std::env::var_os(\"CONFORMANCE_LEDGER\") else {{ return }};\n    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(ledger).expect(\"open the ledger\");\n    writeln!(file, \"{name}\").expect(\"append to the ledger\");\n}}\n"
            ),
        );
    };
    package(
        "a",
        "",
        "/// `a`'s answer.\n#[must_use]\npub fn value() -> u32 {\n    1\n}\n",
    );
    package(
        "b",
        "a = { path = \"../a\" }\n",
        "/// Twice `a`'s answer.\n#[must_use]\npub fn value() -> u32 {\n    a::value() * 2\n}\n",
    );
    package(
        "c",
        "",
        "/// `c`'s answer.\n#[must_use]\npub fn value() -> u32 {\n    3\n}\n",
    );
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let row = format!(
        "[[step]]\nid = \"f-p\"\ngroup = \"lap\"\njournal = \"nextest\"\n\
         run = [\"env\", \"CONFORMANCE_LEDGER={}\", \"CARGO_TARGET_DIR={}\", \"cargo\", \
         \"nextest\", \"run\", \"--workspace\", \"--no-tests=fail\"]\n\
         inputs = [\"Cargo.toml\", \"Cargo.lock\", \"a\", \"b\", \"c\", \".cargo\"]\n\
         tools = [[\"cargo\", \"--version\"]]\n\n",
        ledger.display(),
        dir.with_file_name("packages-target").display()
    );
    commit_file(
        dir,
        "batten.toml",
        &format!("{config}{row}{}", mutants_provision()),
    );
}

/// G5: a green lap over [`packages_into`]'s workspace, the reach seed, then
/// `a`'s source changes. The measured lap runs `a`'s test and `b`'s, which
/// reaches `a` through its dependency, and not `c`'s.
fn case_g5(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, "");
    let host = https_host(
        &name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_repo(&name)),
        ],
    );
    let dir = wired_clone(&name, &host);
    let ledger = dir.with_file_name(format!("ledger-{}", case.id));
    packages_into(&dir, &ledger);
    let state = common::scratch(&format!("{name}-state")).join("state");
    let no_seed = [(batten::mutate::resume::SEED_ENV, "1")];
    let verify = ["land", "verify"];
    let first = lap_wired_env(&dir, &case.id, (&host, &state), &verify, &no_seed);
    assert!(
        first.status.success(),
        "{:?}\n{}{}",
        first.status.code(),
        stdout(&first),
        stderr(&first)
    );
    let seeded = crate::receipt_conformance_traced::seed_reach(&dir, &case.id, (&host, &state));
    assert!(
        seeded.status.success(),
        "the seed: {}{}",
        stdout(&seeded),
        stderr(&seeded)
    );
    commit_file(
        &dir,
        "a/src/lib.rs",
        // A CHANGE THE PROGRAM CARRIES: `1 + 0` folds to the same binary as
        // `1`, and a case keyed on its binary's digest keeps its pass across
        // it, correctly (CLOUD-2995). `2` changes what `a` answers.
        "/// `a`'s answer.\n#[must_use]\npub fn value() -> u32 {\n    2\n}\n",
    );
    let from = ran(&ledger, 0).len();
    let out = lap_wired_env(&dir, &case.id, (&host, &state), &verify, &no_seed);
    let mut outcome = measure(&out, &ledger, from);
    // EACH STEP'S OWN VERDICT, so a step answered from a receipt reads apart
    // from cases the selection held.
    outcome.counters.insert(
        String::from("stages"),
        format!("{:?}", stage_verdicts(&out)),
    );
    let mut packages = ran(&ledger, from);
    packages.sort();
    outcome
        .counters
        .insert(String::from("packages"), packages.join(","));
    // WHAT THE FIRST LAP RAN, so a ledger that never fills reads as the
    // fixture's and not as a skip.
    outcome
        .counters
        .insert(String::from("first_ran"), ran(&ledger, 0)[..from].join(","));
    if packages != ["a", "b"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// A journaled step's case passes cross containers (CLOUD-2959): one
/// container laps `units`, seeds and publishes; a fresh container pulls,
/// changes one unit and laps. What it runs, from the ledger: one unit, every
/// other case's pass found under its content key though no run here made it.
pub(crate) fn journaled_fresh(name: &str, units: usize) -> (Vec<String>, String) {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second};
    let host = https_host(
        name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_repo(name)),
        ],
    );
    let one = wired_clone(name, &host);
    let ledger = one.with_file_name(format!("ledger-{name}"));
    journaled_into(&one, &ledger, units);
    let states = (
        common::scratch(&format!("{name}-state-1")).join("state"),
        common::scratch(&format!("{name}-state-2")).join("state"),
    );
    let no_seed = [(batten::mutate::resume::SEED_ENV, "1")];
    let verify = ["land", "verify"];
    let first = lap_wired_env(&one, name, (&host, &states.0), &verify, &no_seed);
    assert!(first.status.success(), "{}", stderr(&first));
    let seeded = crate::receipt_conformance_traced::seed_reach(&one, name, (&host, &states.0));
    assert!(
        seeded.status.success(),
        "{}{}",
        stdout(&seeded),
        stderr(&seeded)
    );
    let published = lap_wired(&one, name, (&host, &states.0), &["receipt", "publish"]);
    assert!(published.status.success(), "{}", stderr(&published));
    commit_file(&one, "units/u/0.txt", "changed\n");
    let two = wired_second(&format!("{name}-fresh"), &one, &host);
    let pulled = lap_wired(&two, name, (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&ledger, 0).len();
    let out = lap_wired_env(&two, name, (&host, &states.1), &verify, &no_seed);
    assert!(out.status.success(), "{}", stderr(&out));
    // THE STEP'S OWN NOTES, behind the handle its graph line points at: what
    // its selection held, so a miss says whether the hold or the pass failed.
    let notes: String = stderr(&out)
        .lines()
        .filter(|line| line.contains("step graph: ") && line.contains(" f-u "))
        .filter_map(|line| line.split("stderr:").nth(1))
        .filter_map(|rest| rest.split([',', ' ']).next())
        .filter_map(|handle| find_file(&states.1, &format!("stderr-{handle}")))
        .map(|file| std::fs::read_to_string(file).unwrap_or_default())
        .flat_map(|text| {
            text.lines()
                .filter(|line| line.contains("batten note"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        .join(" | ");
    (ran(&ledger, from), notes)
}

/// How many case passes the state repository at `state_git` holds.
#[cfg(unix)]
fn case_passes(state_git: &Path) -> usize {
    state_rows(state_git)
        .iter()
        .filter(|row| row.contains(" test_case/"))
        .count()
}

/// SIGKILL to the process group `pid` leads, as a reclaimed container's lap
/// dies: no handler runs and nothing is flushed.
#[cfg(unix)]
fn kill_group(pid: u32) {
    let group = rustix::process::Pid::from_raw(i32::try_from(pid).expect("a pid")).expect("a pid");
    let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
}

/// A [`Watch`] on every live process whose environment names `owner` as its
/// suite's owner (`BATTEN_SUITE_OWNER`): what a sweep or seed with pid `owner`
/// started. One gone before its pidfd opened is not listed.
#[cfg(unix)]
fn suite_of(owner: u32) -> Vec<Watch> {
    let named = format!("BATTEN_SUITE_OWNER={owner}");
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|environ| {
                environ
                    .split(|byte| *byte == 0)
                    .any(|var| var == named.as_bytes())
            })
        })
        .filter_map(rustix::process::Pid::from_raw)
        .filter_map(|pid| {
            rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()).ok()
        })
        .collect()
}

/// The held lap's pid once its held unit has reported on `report`, whichever
/// comes first of that report and the lap's exit: a lap that never reached the
/// hold panics with its `record` rather than leaving the read blocked.
#[cfg(unix)]
fn held_or_ended(child: std::process::Child, report: &Path, record: &Path) -> u32 {
    let pid = child.id();
    let (said, heard) = std::sync::mpsc::channel::<Option<String>>();
    let reported = said.clone();
    let reader = report.to_path_buf();
    std::thread::spawn(move || {
        let _ = reported.send(std::fs::read_to_string(&reader).ok());
    });
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
        let _ = said.send(None);
    });
    if heard
        .recv()
        .expect("the report or the exit")
        .is_some_and(|held| !held.trim().is_empty())
    {
        return pid;
    }
    // RELEASE THE READER, then say why the lap never held.
    let _ = std::fs::write(report, "");
    panic!(
        "the lap ended before its unit held: {}",
        std::fs::read_to_string(record).unwrap_or_default()
    );
}

/// F6: a wired lap over [`journaled_into`]'s step is killed with every unit
/// passed but the last, which is held open; a fresh container at the same
/// head pulls and laps. Each pass left as its case passed, so the fresh lap
/// keys and runs the one unit left open.
#[cfg(target_os = "linux")]
/// A GREEN, SEEDED BASE (F6's "base record"): the first lap passes every unit
/// and the seed publishes each unit's reach, so the next lap's cases are keyed.
fn seeded_base(
    one: &std::path::Path,
    id: &str,
    (host, state): (&crate::common::state_host::Host, &std::path::Path),
) {
    let green = lap_wired_env(
        one,
        id,
        (host, state),
        &["land", "verify"],
        &[(batten::mutate::resume::SEED_ENV, "1")],
    );
    assert!(green.status.success(), "{}", stderr(&green));
    let seeded = crate::receipt_conformance_traced::seed_reach(one, id, (host, state));
    assert!(
        seeded.status.success(),
        "{}{}",
        stdout(&seeded),
        stderr(&seeded)
    );
}

#[cfg(unix)]
fn case_f6(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second};
    use std::os::unix::process::CommandExt as _;
    let name = own(case, "");
    let state_git = state_repo(&name);
    let host = https_host(
        &name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_git.clone()),
        ],
    );
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name(format!("ledger-{}", case.id));
    journaled_into(&one, &ledger, JOURNALED_UNITS);
    let states = (
        common::scratch(&format!("{name}-state-1")).join("state"),
        common::scratch(&format!("{name}-state-2")).join("state"),
    );
    seeded_base(&one, &case.id, (&host, &states.0));
    // EVERY UNIT'S OWN FILE CHANGES IN ONE COMMIT: each case's reach is the
    // same sites, so each is keyed by what they read now, and all 300 run.
    // (An edit to the code every case reaches moves the sites themselves, and
    // no case can be keyed until its reach is recorded again.)
    for unit in 0..JOURNALED_UNITS {
        common::write(
            &one,
            &format!("units/u/{unit}.txt"),
            &format!("{unit} again\n"),
        );
    }
    common::git_in(&one, &["add", "-A"]);
    common::git_in(&one, &["commit", "-qm", "every unit's file"]);
    let base_passes = case_passes(&state_git);
    // SERIAL, SO THE LAST UNIT BY NAME STARTS AFTER EVERY OTHER HAS PASSED:
    // nextest runs `u0`, `u1`, `u10` … `u99` in that order, and each case's
    // process waits for its own push before it exits.
    let last = "99";
    let fifos = common::scratch(&format!("{name}-fifos"));
    let (report, go) = (fifos.join("report"), fifos.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_at, go_at) = (report.display().to_string(), go.display().to_string());
    let record = fifos.join("lap.stderr");
    let mut command = lap_wired_command(
        &one,
        &case.id,
        (&host, &states.0),
        &["land", "verify"],
        &[
            (batten::mutate::resume::SEED_ENV, "1"),
            ("NEXTEST_TEST_THREADS", "1"),
            ("CONFORMANCE_HOLD_UNIT", last),
            ("CONFORMANCE_REPORT", &report_at),
            ("CONFORMANCE_GO", &go_at),
        ],
    );
    command
        .process_group(0)
        .stderr(std::fs::File::create(&record).expect("create the lap record"));
    let pid = held_or_ended(command.spawn().expect("start the lap"), &report, &record);
    kill_group(pid);
    let mut outcome = measured(&[]);
    outcome.counters.insert(
        String::from("published"),
        (case_passes(&state_git) - base_passes).to_string(),
    );
    let two = wired_second(&format!("{name}-fresh"), &one, &host);
    let pulled = lap_wired(&two, &case.id, (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&ledger, 0).len();
    let before = host.traffic();
    let out = lap_wired_env(
        &two,
        &case.id,
        (&host, &states.1),
        &["land", "verify"],
        &[(batten::mutate::resume::SEED_ENV, "1")],
    );
    let read = host.traffic().bytes_read - before.bytes_read;
    let measured = measure(&out, &ledger, from);
    // B2'S TRAFFIC, as F3 takes it: the same change over two units.
    let (_, small) = journaled_lap(case, 2, "-small");
    outcome
        .counters
        .insert(String::from("bytes_read"), read.to_string());
    outcome.counters.insert(
        String::from("small_bytes_read"),
        small.bytes_read.to_string(),
    );
    if read.abs_diff(small.bytes_read) > TRAFFIC_BOUND {
        outcome.broken.insert(String::from("bytes_read"));
    }
    outcome.counters.extend(measured.counters);
    outcome.broken.extend(measured.broken);
    let units = ran(&ledger, from);
    outcome
        .counters
        .insert(String::from("units"), units.join(","));
    if units != [format!("u{last}")] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`case_f6`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn case_f6(_: &Case) -> Outcome {
    unreachable!("case_f6 holds a unix process boundary")
}

/// F7: the reach seed a green lap leaves is killed with every case recorded
/// but the last, which is held open; after a one-unit change the next lap runs
/// that unit and the held one, never the cases the seed already recorded.
///
/// Fails by: a seed that keys its passes only at its clean end, so a stopped
/// seed leaves nothing held and the next lap runs all 300 — measured on PR
/// #1276, where a seed stopped after 110 minutes and lap `a52495a` reused 0 of
/// 12,801 cases with 1,561 held.
#[cfg(target_os = "linux")]
fn case_f7(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    use std::os::unix::process::CommandExt as _;
    let name = own(case, "");
    let host = https_host(
        &name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_repo(&name)),
        ],
    );
    let dir = wired_clone(&name, &host);
    let ledger = dir.with_file_name(format!("ledger-{}", case.id));
    journaled_into(&dir, &ledger, JOURNALED_UNITS);
    let state = common::scratch(&format!("{name}-state")).join("state");
    let no_seed = [(batten::mutate::resume::SEED_ENV, "1")];
    let verify = ["land", "verify"];
    let first = lap_wired_env(&dir, &case.id, (&host, &state), &verify, &no_seed);
    assert!(first.status.success(), "{}", stderr(&first));
    // THE SEED, HELD AT THE LAST UNIT BY NAME and killed there: serial, so
    // every other case's reach is recorded before it.
    let provisioned = {
        use crate::common::StateHome as _;
        let mut command = common::batten();
        command.current_dir(&dir).args(["provision", "apply"]);
        command
            .state_dir(&state)
            .output()
            .expect("provision the fixture")
    };
    assert!(provisioned.status.success(), "{}", stderr(&provisioned));
    let last = "99";
    let fifos = common::scratch(&format!("{name}-fifos"));
    let (report, go) = (fifos.join("report"), fifos.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_at, go_at) = (report.display().to_string(), go.display().to_string());
    let record = fifos.join("seed.stderr");
    let mut seed = lap_wired_command(
        &dir,
        &case.id,
        (&host, &state),
        &["mutate", "cargo"],
        &[
            (batten::mutate::resume::SEED_ENV, "1"),
            (batten::mutate::schema::PHASE, "reach"),
            ("NEXTEST_TEST_THREADS", "1"),
            ("CONFORMANCE_HOLD_UNIT", last),
            ("CONFORMANCE_REPORT", &report_at),
            ("CONFORMANCE_GO", &go_at),
        ],
    );
    seed.process_group(0)
        .stdout(std::fs::File::create(fifos.join("seed.stdout")).expect("create the seed stdout"))
        .stderr(std::process::Stdio::piped());
    let mut child = seed.spawn().expect("start the seed");
    // THE KILL COMES AFTER A SEAL, AS IN THE FIELD: held, all 299 other cases
    // are finished, past `REACH_PUBLISH_FLOOR`, so the watcher's next poll
    // seals and says so. Killed at the hold itself, F7 measured a seal cut
    // short by the test's own timing, not what a kill costs.
    let (sealed, seal) = std::sync::mpsc::channel::<()>();
    let stderr = child.stderr.take().expect("the seed's stderr");
    let copied = record.clone();
    std::thread::spawn(move || {
        use std::io::{BufRead as _, Write as _};
        let mut file = std::fs::File::create(&copied).expect("create the seed record");
        for line in std::io::BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
        {
            let _ = writeln!(file, "{line}");
            if line.contains("at the seal of") {
                let _ = sealed.send(());
            }
        }
    });
    let pid = held_or_ended(child, &report, &record);
    let _ = seal.recv();
    kill_group(pid);
    // A SIGKILLED SEED ENDS ITS SUITE (watch_owner_as): its nextest leads a
    // group of its own, so the kill above misses it, and eight runs left eight
    // under init holding the held case for hours. Each process naming the seed
    // as its suite's owner must exit; one that never does times the case out.
    for left in suite_of(pid) {
        await_gone(&left);
    }
    commit_file(&dir, "units/u/0.txt", "changed\n");
    let from = ran(&ledger, 0).len();
    let out = lap_wired_env(&dir, &case.id, (&host, &state), &verify, &no_seed);
    let mut outcome = measure(&out, &ledger, from);
    let units = ran(&ledger, from);
    outcome
        .counters
        .insert(String::from("units"), units.join(","));
    // WHAT A KILL MAY COST: the cases finished after the last in-flight seal.
    // The first seal is at `REACH_PUBLISH_FLOOR` finished records and the next
    // at twice that, so of the 299 finished here at most 299 − floor went
    // unsealed; with the changed unit and the held one, that bounds the run.
    let bound = 2 + (JOURNALED_UNITS - 1 - batten::mutate::schema::REACH_PUBLISH_FLOOR);
    let runs = |unit: &str| units.iter().any(|ran| ran == unit);
    if !(runs("u0") && runs(&format!("u{last}")) && units.len() <= bound) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`case_f7`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn case_f7(_: &Case) -> Outcome {
    unreachable!("case_f7 holds a unix process boundary")
}

/// The published entries F4's store host holds that no pull has imported.
const SEED_REMOTE: usize = 10_000;

/// F4's two seeds at once: the container's own store ([`seed_store`]) and
/// the host's ([`seed_remote`]).
fn seed_both(dir: &Path, state_git: &Path) {
    seed_store(dir);
    // THE SEEDED STORE HOLDS WHAT IT WAS SEEDED WITH, AND NOTHING THIS CLONE
    // PULLED: the template replaces the store a pull filled, so the clone's
    // pulled markers would claim rows it no longer holds, and every lap
    // after would skip the slots carrying them. A clone that never pulled
    // into this store has none.
    for reference in common::git_in(
        dir,
        &["for-each-ref", "--format=%(refname)", "refs/batten/pulled/"],
    )
    .lines()
    {
        common::git_in(dir, &["update-ref", "-d", reference]);
    }
    seed_remote(state_git);
}

/// [`SEED_REMOTE`] receipts published on the host's state repository and
/// never pulled: one commit on slot `0f`, laid out as `publish` lays rows
/// (`<table>/<shard>/<key hex>`, one encoded row per blob), written by one
/// `git fast-import` rather than through `receipt publish`.
fn seed_remote(state_git: &Path) {
    use batten_facts::unit_store::{NO_ORIGIN, Row, STEP, encode_row};
    use std::io::Write as _;
    let mut stream: Vec<u8> = Vec::new();
    let message = b"seeded entries\n";
    let _ = write!(
        stream,
        "commit refs/heads/batten/store/0f\ncommitter c <c@example.com> 1700000000 +0000\ndata {}\n",
        message.len()
    );
    stream.extend_from_slice(message);
    // ON TOP OF A SLOT A PUBLISH ALREADY WROTE, so its rows stay and the
    // update is a fast-forward fast-import accepts.
    {
        use batten::capture::Streamed as _;
        let tip = common::git_command(
            state_git,
            &["rev-parse", "--verify", "-q", "refs/heads/batten/store/0f"],
        )
        .streamed_output()
        .expect("run git rev-parse");
        if tip.status.success() {
            let _ = writeln!(stream, "from {}", stdout(&tip).trim());
        }
    }
    for index in 0..SEED_REMOTE {
        let mut key = vec![0xfe_u8; 8];
        key.extend_from_slice(&(index as u64).to_be_bytes());
        let hex: String = key.iter().fold(String::new(), |mut hex, byte| {
            let _ = std::fmt::Write::write_fmt(&mut hex, format_args!("{byte:02x}"));
            hex
        });
        let body = encode_row(&Row {
            key,
            value: b"seeded".to_vec(),
            commit: String::from("seed"),
            sealed: false,
            exported: true,
            step: String::from("seed"),
            branch: String::from("seed/remote"),
            minter: NO_ORIGIN.to_owned(),
        });
        let _ = write!(
            stream,
            "M 100644 inline {STEP}/{}/{hex}\ndata {}\n",
            &hex[..2],
            body.len()
        );
        stream.extend_from_slice(&body);
        stream.push(b'\n');
    }
    let path = state_git.join("seed.stream");
    std::fs::write(&path, stream).expect("write the seed stream");
    {
        use batten::capture::Streamed as _;
        let imported = common::git_command(state_git, &["fast-import", "--quiet"])
            .stdin(std::fs::File::open(&path).expect("open the seed stream"))
            .streamed_output()
            .expect("run git fast-import");
        assert!(imported.status.success(), "{}", stderr(&imported));
    }
    std::fs::remove_file(&path).unwrap_or_default();
}

/// Whether every counter each of `like`'s expectations states holds in
/// `outcome`: an F case's "every counter equals A1's".
fn states_hold(outcome: &Outcome, like: &[&str]) -> bool {
    cases()
        .case
        .iter()
        .filter(|other| like.contains(&other.id.as_str()))
        .flat_map(stated)
        .all(|(name, want)| outcome.counters.get(&name) == Some(&want))
}

/// T2 and T3: `receipt publish` held at its push (T2) or `receipt pull` held
/// at its ref listing (T3), its stderr kept as the record. The record's last
/// line must be `wait push|read <remote>`; the killed verb leaves no process,
/// and the same command again exits 0, a publish leaving the receipt ref.
#[cfg(target_os = "linux")]
fn held_store_call(id: &str) -> Outcome {
    use crate::common::StateHome as _;
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{
        ORIGIN_PATH, STATE_PATH, record as mint, state_repo, verb, wired_clone,
    };
    let push = id == "T2";
    let case = format!("scenario-{}-{}", id.to_lowercase(), std::process::id());
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(&case));
    let host = https_host(
        &case,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&case, &host);
    let state = common::scratch(&format!("{case}-state")).join("state");
    mint(&one, &state, "verify");
    let (service, kind, verb_name) = if push {
        ("/git-receive-pack", "push", "publish")
    } else {
        ("info/refs?service=git-upload-pack", "read", "pull")
    };
    host.fault_on(service, Fault::NeverAnswer);
    let record = common::scratch(&format!("{case}-record")).join("record");
    let mut held = common::batten();
    held.args(["receipt", verb_name])
        .current_dir(&one)
        .env(batten::session::STATE_REPO_ENV, STATE_PATH)
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env(MARK, &case)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(&record).expect("create the record"));
    let mut child = held.state_dir(&state).spawn().expect("start the verb");
    host.await_request(service);
    let mut outcome = Outcome::default();
    let still = child.try_wait().expect("poll the verb").is_none();
    let named = lap_record_last(&one).as_deref() == Some(format!("wait {kind} receipts").as_str());
    child.kill().expect("SIGKILL the verb");
    child.wait().expect("reap the verb");
    let again = verb(&one, &state, &host, STATE_PATH, verb_name);
    let landed = !push
        || common::git_in(&state_git, &["for-each-ref", "--format=%(refname)"])
            .lines()
            .any(|name| name.starts_with("refs/heads/"));
    if !still || !named || procs_left(&case) != 0 || again.status.code() != Some(0) || !landed {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`held_store_call`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn held_store_call(_: &str) -> Outcome {
    unreachable!("held_store_call holds a unix process boundary")
}

/// The last line of the lap record under `dir`'s `.git`: the file holding a
/// line starting `wait `, which only the lap record carries.
#[cfg(target_os = "linux")]
fn lap_record_last(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(lap_record_path(dir)?).ok()?;
    text.lines().last().map(str::to_owned)
}

/// The lap record under `dir`'s `.git`: the file holding a line starting
/// `wait `, which only the lap record carries.
#[cfg(target_os = "linux")]
fn lap_record_path(dir: &Path) -> Option<PathBuf> {
    fn walk(path: &Path) -> Option<PathBuf> {
        let Ok(entries) = std::fs::read_dir(path) else {
            let text = std::fs::read_to_string(path).ok()?;
            return text
                .lines()
                .any(|line| line.starts_with("wait "))
                .then(|| path.to_path_buf());
        };
        entries.flatten().find_map(|entry| walk(&entry.path()))
    }
    walk(&dir.join(".git"))
}

/// Block, on inotify and never a clock, until the lap record under `dir`
/// ends with `line`; `false` if `child` exits first.
#[cfg(target_os = "linux")]
fn await_record_last(dir: &Path, line: &str, child: &mut std::process::Child) -> bool {
    use rustix::fs::inotify;
    let watch = inotify::init(inotify::CreateFlags::CLOEXEC).expect("inotify");
    let mut events = [0_u8; 4096];
    loop {
        if lap_record_last(dir).as_deref() == Some(line) {
            return true;
        }
        if child.try_wait().ok().flatten().is_some() {
            return false;
        }
        match lap_record_path(dir) {
            Some(record) => {
                inotify::add_watch(&watch, &record, inotify::WatchFlags::MODIFY)
                    .expect("watch the record");
            }
            None => {
                inotify::add_watch(
                    &watch,
                    dir.join(".git"),
                    inotify::WatchFlags::CREATE | inotify::WatchFlags::MODIFY,
                )
                .expect("watch the git dir");
            }
        }
        // THE CHILD'S EXIT WAKES THE WAIT TOO: a lap that ends between the
        // check above and this poll would otherwise leave it waiting forever.
        let exited = rustix::process::pidfd_open(
            rustix::process::Pid::from_child(child),
            rustix::process::PidfdFlags::empty(),
        )
        .expect("a pidfd on the lap");
        let mut fds = [
            rustix::event::PollFd::new(&watch, rustix::event::PollFlags::IN),
            rustix::event::PollFd::new(&exited, rustix::event::PollFlags::IN),
        ];
        let _ = rustix::event::poll(&mut fds, None);
        if fds[0].revents().contains(rustix::event::PollFlags::IN) {
            let _ = rustix::io::read(&watch, &mut events);
        }
    }
}

/// Conformance T6: see its arm in [`scenario_t`].
#[cfg(target_os = "linux")]
fn disk_fills(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "a.txt", "a changed\n");
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("{}-{}", case.id, std::process::id());
    let mut child = lap_held(&dir, &mark, ("f-a", false), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
        .expect("the held unit's stat");
    let parent: i32 = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().nth(1))
        .and_then(|field| field.parse().ok())
        .expect("the held unit's parent");
    rustix::process::prlimit(
        rustix::process::Pid::from_raw(parent),
        rustix::process::Resource::Fsize,
        rustix::process::Rlimit {
            current: Some(1),
            maximum: None,
        },
    )
    .expect("limit the step's file size");
    std::fs::write(&go, "go\n").expect("release the held unit");
    let full = child.wait().expect("the lap ends on its own");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    if full.success() || !out.status.success() || ran(&ledger, from) != ["f-a"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`disk_fills`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn disk_fills(_: &Case) -> Outcome {
    unreachable!("disk_fills holds a unix process boundary")
}

/// Conformance T8: see its arm in [`scenario_t`].
#[cfg(target_os = "linux")]
fn pin_moves(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("{}-{}", case.id, std::process::id());
    let mut child = lap_held(&dir, &mark, ("f-b", false), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    let pinned = config.replacen(
        "version = 1\n",
        &format!(
            "version = 1\nengine = {{ release = \"v{}\" }}\n",
            env!("CARGO_PKG_VERSION")
        ),
        1,
    );
    commit_file(&dir, "batten.toml", &pinned);
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    common::await_gone_fd(&pidfd);
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &mark);
    let mut outcome = measure(&out, &ledger, from);
    if !out.status.success() || ran(&ledger, from) != ["f-b"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`pin_moves`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn pin_moves(_: &Case) -> Outcome {
    unreachable!("pin_moves holds a unix process boundary")
}

/// Conformance T9: see its arm in [`scenario_t`].
#[cfg(target_os = "linux")]
fn lock_held(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("{}-{}", case.id, std::process::id());
    let mut first = lap_held(&dir, &mark, ("f-b", false), (&report, &go), None, None, &[]);
    std::fs::read_to_string(&report).expect("the held unit reports");
    // THE SECOND RUNNER IS A STEP, NOT A LAP: `land verify` is one per clone
    // and refuses a second outright, so only `step run f-b` reaches the lock
    // the first lap's `f-b` holds, and waits there.
    let mut second = crate::receipt_conformance_traced::second_runner(&dir, (MARK, &mark));
    let named = await_record_last(&dir, "wait step-lock f-b", &mut second);
    second.kill().expect("SIGKILL the waiting runner");
    second.wait().expect("reap the waiting runner");
    std::fs::write(&go, "go\n").expect("release the held unit");
    let held = first.wait().expect("the first lap ends");
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &mark);
    let mut outcome = measure(&out, &ledger, from);
    // EACH HOLD SAYS WHETHER IT HELD, so a broken T9 names the wait it lost
    // rather than one `behaviour` for seven.
    let holds = [
        ("lock", named && held.success() && out.status.success()),
        ("retention", retention_held(&dir, &mark, (&report, &go))),
        ("output", output_held(&dir, &mark, (&report, &go))),
        ("worktree", worktree_held(case, (&report, &go))),
        ("fold", fold_held(case, (&report, &go))),
    ];
    for (wait, ok) in holds {
        if !ok {
            outcome
                .counters
                .insert(format!("lost_{wait}"), String::from("1"));
            outcome.broken.insert(String::from("behaviour"));
        }
    }
    // A CHILD'S EXIT AND A FETCH ARE T1'S AND T3'S HOLDS; A LOCK, A RETENTION
    // PASS, A STALLED OUTPUT PIPE, A WORKTREE COMMAND AND A FOLD ARE THIS
    // ONE'S, each held at its own stop and named by the record's last line.
    outcome
}

/// [`lock_held`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn lock_held(_: &Case) -> Outcome {
    unreachable!("lock_held holds a unix process boundary")
}

/// T9, a fold: a one-unit journaled nextest step (the smallest suite that
/// reaches the fold), held at the engine's `F1` stop as it folds its passed
/// cases. The lap record's last line is `wait fold f-u`; killed there, the
/// same command again proceeds.
#[cfg(target_os = "linux")]
fn fold_held(case: &Case, (report, go): (&Path, &Path)) -> bool {
    use batten_facts::stop::{GO, REPORT, STOP};
    let (dir, ledger) = fixture(&own(case, "-fold"));
    // THE UNITS CRATE BUILDS INSIDE ITS OWN INPUTS: ignored, so a killed
    // lap's build output is never a moved input to the lap after it.
    commit_file(&dir, ".gitignore", "units/target/\n");
    journaled_into(&dir, &ledger, 1);
    let mark = format!("{}-fold-{}", case.id, std::process::id());
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, "F1"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    let mut held = lap_held(&dir, &mark, ("", false), (report, go), None, None, &envs);
    let named = await_record_last(&dir, "wait fold f-u", &mut held);
    held.kill().expect("SIGKILL the held lap");
    held.wait().expect("reap the held lap");
    let again = lap(&dir, &mark);
    named && again.status.success()
}

/// T9, a worktree command: `land lap --hold` in a wired container, held at
/// the engine's `WT1` stop as it provisions the lap's worktree. The lap
/// record's last line is `wait worktree`; killed there, the same command
/// again proceeds. `--hold` never leases, pushes or readies.
#[cfg(target_os = "linux")]
fn worktree_held(case: &Case, (report, go): (&Path, &Path)) -> bool {
    use batten_facts::stop::{GO, REPORT, STOP};
    let pool = Pool::new(&format!("{}-worktree", case.id.to_lowercase()));
    let (dir, state) = pool.container();
    // THE BRANCH IS ON THE ORIGIN, as a lapped branch is: `land lap` leases
    // against the remote's copy and refuses a branch it does not advertise.
    let branch = common::git_in(&dir, &["branch", "--show-current"]);
    push_to_origin(&pool, &dir, &format!("HEAD:{branch}"));
    let tag = format!("{}-{}", case.id, std::process::id());
    let args = ["land", "lap", "--hold"];
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    // NO ENTRY GATES: this repository's own `LAND_ENTRY_GATES` reaches the
    // suite's environment, and the fixture declares none of them.
    let envs = [
        (STOP, "WT1"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
        ("LAND_ENTRY_GATES", ""),
    ];
    let mut command = lap_wired_command(&dir, &tag, (&pool.host, &state), &args, &envs);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut held = command.spawn().expect("start the held lap");
    let named = await_record_last(&dir, "wait worktree", &mut held);
    held.kill().expect("SIGKILL the held lap");
    held.wait().expect("reap the held lap");
    let again = lap_wired_env(
        &dir,
        &tag,
        (&pool.host, &state),
        &args,
        &[("LAND_ENTRY_GATES", "")],
    );
    named && again.status.success()
}

/// T9, a write to a stalled output pipe: the lap's stderr is a pipe nobody
/// reads, filled to its last page slot first, so the lap's first lines merge
/// into that slot and its first forwarded line meets a full pipe. Held at
/// `P1`, the lap record's last line is `wait output`; killed there, the same
/// command again proceeds.
#[cfg(target_os = "linux")]
fn output_held(dir: &Path, mark: &str, (report, go): (&Path, &Path)) -> bool {
    use batten_facts::stop::{GO, REPORT, STOP};
    use std::io::Write as _;
    let (reader, mut writer) = std::io::pipe().expect("a pipe");
    // A DEFAULT PIPE IS 16 PAGE SLOTS, and poll reports it full once every
    // slot holds data: 15 whole pages leave exactly one for the lap.
    writer
        .write_all(&vec![b'.'; 15 * 4096])
        .expect("fill all but one page slot");
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, "P1"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    let mut command = lap_held_command(dir, mark, ("", false), (report, go), None, None, &envs);
    command.stderr(writer);
    let mut held = command.spawn().expect("start the lap");
    let named = await_record_last(dir, "wait output", &mut held);
    held.kill().expect("SIGKILL the held lap");
    held.wait().expect("reap the held lap");
    drop(reader);
    named && lap(dir, mark).status.success()
}

/// T9, a retention pass: with a `[records] budget` committed, a lap is held
/// at the engine's `R1` stop, inside its entry's retention pass. The lap
/// record's last line is `wait retention`; killed there, the same command
/// again proceeds.
#[cfg(target_os = "linux")]
fn retention_held(dir: &Path, mark: &str, (report, go): (&Path, &Path)) -> bool {
    use batten_facts::stop::{GO, REPORT, STOP};
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(
        dir,
        "batten.toml",
        &format!("{config}\n[records]\nbudget = 1099511627776\n"),
    );
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, "R1"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    let mut held = lap_held(dir, mark, ("", false), (report, go), None, None, &envs);
    let named = await_record_last(dir, "wait retention", &mut held);
    held.kill().expect("SIGKILL the held lap");
    held.wait().expect("reap the held lap");
    named && lap(dir, mark).status.success()
}

/// D3 and D4: `topic` (off `main`) changes `b.txt` and laps; `main` moves
/// by changing `a.txt` and laps; `topic` rebases onto it, no conflict, and
/// laps. D3 compares to the pre-rebase record (`diff_base=record`), keys at
/// most the one unit the target's move reaches, and runs none. D4 first
/// prunes the pre-rebase commit, so its record's tree cannot be read and the
/// lap compares to the target (`diff_base=target`), running the same.
fn rebased_onto_lapped_target(case: &Case) -> Outcome {
    rebased_onto_lapped_target_as(case, ("", &[]))
}

/// [`rebased_onto_lapped_target`], run in a clone of the fixture made with
/// `how` (conformance E11: `--depth 1` or `--filter=blob:none`) right after
/// it is built, so every later commit, lap and rebase is in that clone.
fn rebased_onto_lapped_target_as(case: &Case, (label, how): (&str, &[&str])) -> Outcome {
    let (built, ledger) = fixture(&own(case, label));
    let dir = if how.is_empty() {
        built
    } else {
        let clone = built.with_extension("clone");
        common::git_in(&built, &["config", "uploadpack.allowFilter", "true"]);
        let url = format!("file://{}", built.display());
        let mut args = vec!["clone", "-q"];
        args.extend_from_slice(how);
        args.extend([url.as_str(), clone.to_str().expect("a UTF-8 path")]);
        common::git_in(built.parent().expect("a parent"), &args);
        common::git_in(&clone, &["checkout", "-qB", "main"]);
        clone
    };
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    common::git_in(
        &dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    common::git_in(&dir, &["checkout", "-qb", "topic"]);
    commit_file(&dir, "b.txt", "topic\n");
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    commit_file(&dir, "a.txt", "moved\n");
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    let target = lap(&dir, &case.id);
    assert!(target.status.success(), "{}", stderr(&target));
    common::git_in(&dir, &["checkout", "-q", "topic"]);
    if case.id == "D12" {
        // ANOTHER CONTAINER rebases and force-pushes: the new tip arrives by
        // fetch and replaces the branch, and the old tip this container
        // lapped is still in its object store, so D12 reads as D3.
        let other = dir.with_extension("other");
        let _ = std::fs::remove_dir_all(&other);
        let (from, to) = (dir.to_string_lossy(), other.to_string_lossy());
        common::git_in(
            dir.parent().expect("a parent"),
            &["clone", "-q", "-b", "topic", &from, &to],
        );
        common::git_in(&other, &["rebase", "-q", "origin/main"]);
        common::git_in(&dir, &["fetch", "-q", &to, "topic"]);
        common::git_in(&dir, &["reset", "-q", "--hard", "FETCH_HEAD"]);
    } else {
        common::git_in(&dir, &["rebase", "-q", "main"]);
    }
    // D4 IS A FRESH CONTAINER, NOT A PRUNE: a gc in this one keeps whatever
    // a worktree or ref here still names, so the pre-rebase tree can survive
    // it and the record would rightly answer. A clone holds only what is
    // reachable from the branches it fetched, and the store carries over.
    let (lap_dir, want) = if case.id == "D4" {
        let fresh = dir.with_extension("fresh");
        let _ = std::fs::remove_dir_all(&fresh);
        let (from, to) = (dir.to_string_lossy(), fresh.to_string_lossy());
        common::git_in(
            dir.parent().expect("a parent"),
            &["clone", "-q", "--no-local", "-b", "topic", &from, &to],
        );
        common::git_in(
            &fresh,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        let records = |root: &Path| root.join(".git").join("batten-records");
        common::copy_tree(&records(&dir), &records(&fresh));
        (fresh, "target")
    } else {
        (dir.clone(), "record")
    };
    let from = ran(&ledger, 0).len();
    let out = lap(&lap_dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    let keys = outcome
        .counters
        .get("keys")
        .and_then(|keys| keys.parse::<usize>().ok());
    if !out.status.success()
        || outcome.counters.get("diff_base").map(String::as_str) != Some(want)
        || keys.is_none_or(|keys| keys > 1)
        || !ran(&ledger, from).is_empty()
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// A7: one address holds a pass and a failure for `f-a`. A green lap mints
/// the pass; a failure for the same key is written beside it, the evidence a
/// second writer carries. The next lap runs `f-a` alone, says it is flaky and
/// is not green, and the store still holds one row per (key, verdict).
fn pass_and_failure_at_one_key(case: &Case) -> Outcome {
    use batten_facts::unit_store::{STEP, open};
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let forged_over: String;
    let passes = |units: &batten_facts::unit_store::Units, verdict: &[u8]| {
        units
            .scan_prefix(STEP, b"f-a\0")
            .expect("the step table")
            .into_iter()
            .filter(|row| row.key.ends_with(verdict))
            .collect::<Vec<_>>()
    };
    {
        let units = open(&store).expect("open the lap's store");
        let all = passes(&units, b"\0pass");
        forged_over = all
            .iter()
            .map(|row| String::from_utf8_lossy(&row.key).replace('\0', "|"))
            .collect::<Vec<_>>()
            .join(",");
        let pass = all.into_iter().last().expect("f-a's pass");
        let mut key = pass.key.clone();
        key.truncate(key.len() - b"pass".len());
        key.extend_from_slice(b"fail");
        let first_line = String::from_utf8_lossy(&pass.value)
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned();
        // A RECEIPT CARRIES ITS READS (B15): the store refuses a step receipt
        // without its `reads` line, so the forged failure keeps the pass's.
        let reads: String = String::from_utf8_lossy(&pass.value)
            .lines()
            .filter(|line| line.starts_with(batten_facts::unit_store::READS_LINE))
            .fold(String::new(), |mut all, line| {
                all.push_str(line);
                all.push('\n');
                all
            });
        let failure = format!("{first_line} exit 1\n{reads}");
        units
            .put(STEP, &key, failure.as_bytes(), &pass.commit)
            .expect("write the opposite verdict");
    }
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let mut outcome = measure(&out, &ledger, from);
    // REPORTED THROUGH ITS POINTER: a node that ran keeps its stderr behind
    // the `stderr:<digest>` handle on its graph line, so the step's flaky
    // line is read where the lap points, as `measure` reads its counters.
    let captured: String = stderr(&out)
        .lines()
        .filter(|line| line.contains("step graph: ") && line.contains(" f-a "))
        .filter_map(|line| line.split("stderr:").nth(1))
        .filter_map(|rest| rest.split([',', ' ']).next())
        .filter_map(|handle| find_file(common::scratch_state_root(), &format!("stderr-{handle}")))
        .map(|file| std::fs::read_to_string(file).unwrap_or_default())
        .collect();
    let said_flaky = format!("{}{}{captured}", stdout(&out), stderr(&out)).contains("flaky");
    let units = open(&store).expect("open the lap's store");
    let once = passes(&units, b"\0pass").len() == 1 && passes(&units, b"\0fail").len() == 1;
    if out.status.success() || !said_flaky || !once || ran(&ledger, from) != ["f-a"] {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("lap_stderr"), stderr(&out));
        outcome
            .counters
            .insert(String::from("pass_rows"), forged_over);
        outcome.counters.insert(
            String::from("checks"),
            format!(
                "said_flaky={said_flaky} once={once} pass={} fail={}",
                passes(&units, b"\0pass").len(),
                passes(&units, b"\0fail").len()
            ),
        );
    }
    outcome
}

/// P5: two containers at one head publish opposite verdicts for the flaky
/// unit's one key; a third pulls both and laps, and A7 must hold: the unit
/// runs once and the lap is not green.
fn opposite_verdicts(case: &Case) -> Outcome {
    let pool = Pool::new(&case.id.to_lowercase());
    common::write(&pool.one, "x.txt", "x\n");
    let config = std::fs::read_to_string(pool.one.join("batten.toml")).expect("the config");
    commit_file(
        &pool.one,
        "batten.toml",
        &format!("{config}{}", unit_row(&FLAKY, &pool.ledger)),
    );
    pushed(&pool, &pool.one, "HEAD:refs/heads/work");
    let tag = format!("{}-{}", case.id.to_lowercase(), std::process::id());
    let sentinel = pool.ledger.with_file_name(FLAKY_SENTINEL);
    let (green, green_state) = pool.container();
    let passed = lap_wired(
        &green,
        &tag,
        (&pool.host, &green_state),
        &["land", "verify"],
    );
    assert!(passed.status.success(), "{}", stderr(&passed));
    std::fs::write(&sentinel, "").expect("raise the sentinel");
    let (red, red_state) = pool.container();
    let from = ran(&pool.ledger, 0).len();
    let failed = lap_wired(&red, &tag, (&pool.host, &red_state), &["land", "verify"]);
    if failed.status.success() {
        // THE SECOND WRITER NEVER WROTE: its lap answered the flaky unit from
        // the first container's pass and ran nothing, so the opposite verdict
        // P5 is about was never published. That lap is the measurement.
        let mut outcome = measure(&failed, &pool.ledger, from);
        outcome.broken.insert(String::from("behaviour"));
        return outcome;
    }
    let (third, third_state) = pool.container();
    let pulled = lap_wired(
        &third,
        &tag,
        (&pool.host, &third_state),
        &["receipt", "pull"],
    );
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&pool.ledger, 0).len();
    let out = lap_wired(
        &third,
        &tag,
        (&pool.host, &third_state),
        &["land", "verify"],
    );
    let ran_now = ran(&pool.ledger, from);
    let mut outcome = measure(&out, &pool.ledger, from);
    if ran_now != [FLAKY.step] || out.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// One lap's counters: the engine's `step counters` and the harness's `ran`,
/// read from the ledger from line `from` on.
/// P8/P11's setup: a wired lap killed with `f-b` held at its start, after
/// `f-a`'s receipt was pushed (awaited as an event); a fresh clone pulls and
/// laps. The fresh lap's outcome, measured from the ledger after the kill.
#[cfg(target_os = "linux")]
fn killed_after_one_push(name: &str) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second};
    let case = format!("{name}-{}", std::process::id());
    let at = |what: &str| format!("scenario-{name}{what}");
    let origin = state_repo(&at("-origin"));
    let state_git = state_repo(&at(""));
    let host = https_host(
        &at(""),
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)],
    );
    let one = wired_clone(&at(""), &host);
    let ledger = one.with_file_name(format!("ledger-{name}"));
    units_into(&one, &ledger);
    let states = (
        common::scratch(&at("-state-1")).join("state"),
        common::scratch(&at("-state-2")).join("state"),
    );
    let root = common::scratch(&at("-fifos"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mut child = lap_held(
        &one,
        &case,
        ("f-b", false),
        (&report, &go),
        None,
        Some((&host, &states.0)),
        &[],
    );
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    assert_eq!(ran(&ledger, 0), ["f-a"], "f-a finished, f-b held");
    // THE SETUP'S PUSH, AWAITED AS AN EVENT: `f-a`'s receipt is in the
    // store before the kill, which is what "pushed before the next unit
    // ends" asks of the setup.
    host.await_applied("/git-receive-pack", 1);
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    let two = wired_second(&at(""), &one, &host);
    let pulled = lap_wired(&two, &case, (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let from = ran(&ledger, 0).len();
    let outcome = measure(
        &lap_wired(&two, &case, (&host, &states.1), &["land", "verify"]),
        &ledger,
        from,
    );
    common::await_gone_fd(&pidfd);
    outcome
}

/// [`killed_after_one_push`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn killed_after_one_push(_: &str) -> Outcome {
    unreachable!("killed_after_one_push holds a unix process boundary")
}

/// A wired `receipt publish` started and left running, its output discarded.
#[cfg(target_os = "linux")]
fn publish_spawned(
    dir: &Path,
    case: &str,
    (host, state): (&crate::common::state_host::Host, &Path),
) -> std::process::Child {
    use crate::common::StateHome as _;
    let mut command = common::batten();
    command
        .args(["receipt", "publish"])
        .env(MARK, case)
        .env(
            batten::session::STATE_REPO_ENV,
            crate::receipt_publish::STATE_PATH,
        )
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command.state_dir(state).spawn().expect("start the publish")
}

/// [`publish_spawned`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn publish_spawned(
    _: &Path,
    _: &str,
    _: (&crate::common::state_host::Host, &Path),
) -> std::process::Child {
    unreachable!("publish_spawned holds a unix process boundary")
}

/// A shard pool over the fixture (CLOUD-1544): one origin clone, a loopback
/// state host, and a container per share per pass, each its own clone and
/// state, all appending to one units ledger.
struct Pool {
    name: String,
    host: crate::common::state_host::Host,
    /// The state repository the host serves: what `pushed` is read from.
    state_git: PathBuf,
    one: PathBuf,
    ledger: PathBuf,
    containers: std::cell::Cell<usize>,
}

impl Pool {
    fn new(name: &str) -> Self {
        use crate::common::state_host::https_host;
        use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
        let origin = state_repo(&format!("scenario-{name}-origin"));
        let state_git = state_repo(&format!("scenario-{name}"));
        let host = https_host(
            &format!("scenario-{name}"),
            vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
        );
        let one = wired_clone(&format!("scenario-{name}"), &host);
        let ledger = one.with_file_name(format!("ledger-{name}"));
        units_into(&one, &ledger);
        Self {
            name: name.to_owned(),
            host,
            state_git,
            one,
            ledger,
            containers: std::cell::Cell::new(0),
        }
    }

    /// A fresh container: a clone of the origin clone at its head, and a state
    /// directory of its own.
    fn container(&self) -> (PathBuf, PathBuf) {
        self.container_as(&[])
    }

    /// [`Pool::container`], cloned with `how` (conformance E11): empty for a
    /// full clone, else as `wired_second_as` takes it.
    fn container_as(&self, how: &[&str]) -> (PathBuf, PathBuf) {
        let n = self.containers.get();
        self.containers.set(n + 1);
        let case = format!("scenario-{}-c{n}", self.name);
        let dir = if how.is_empty() {
            crate::receipt_publish::wired_second(&case, &self.one, &self.host)
        } else {
            crate::receipt_publish::wired_second_as(&case, &self.one, &self.host, how)
        };
        (dir, common::scratch(&format!("{case}-state")).join("state"))
    }

    /// Lap `share` of `of` in a fresh container, after a pull when `pull`:
    /// the units it ran, in order.
    fn share(&self, (share, of): (usize, usize), pull: bool) -> Vec<String> {
        let (dir, state) = self.container();
        let case = format!("{}-{}", self.name, std::process::id());
        if pull {
            let pulled = lap_wired(&dir, &case, (&self.host, &state), &["receipt", "pull"]);
            assert!(pulled.status.success(), "{}", stderr(&pulled));
        }
        let from = ran(&self.ledger, 0).len();
        let spelled = format!("{share}/{of}");
        let out = lap_wired_env(
            &dir,
            &case,
            (&self.host, &state),
            &["land", "verify"],
            &[(batten::step::LAP_SHARE_ENV, &spelled)],
        );
        assert!(out.status.code().is_some(), "{}", stderr(&out));
        ran(&self.ledger, from)
    }

    /// Lap `share` of `of` in a fresh container, held at `unit`'s start, and
    /// kill it there: a share that never returns. A pidfd on the held unit, to
    /// await once a later lap has run.
    #[cfg(target_os = "linux")]
    fn killed_share(&self, (share, of): (usize, usize), unit: &str) -> std::os::fd::OwnedFd {
        let (dir, state) = self.container();
        let case = format!("{}-killed-{}", self.name, std::process::id());
        let root = common::scratch(&format!("scenario-{}-killed-fifos", self.name));
        let (report, go) = (root.join("report"), root.join("go"));
        common::fifo(&report);
        common::fifo(&go);
        let spelled = format!("{share}/{of}");
        let mut child = lap_held(
            &dir,
            &case,
            (unit, false),
            (&report, &go),
            None,
            Some((&self.host, &state)),
            &[(batten::step::LAP_SHARE_ENV, &spelled)],
        );
        let pid = std::fs::read_to_string(&report).expect("the held unit reports");
        let pidfd = rustix::process::pidfd_open(
            rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
            rustix::process::PidfdFlags::empty(),
        )
        .expect("a pidfd on the held unit");
        child.kill().expect("SIGKILL the share");
        child.wait().expect("reap the share");
        pidfd
    }

    /// Every share of `of` in turn, each pulling first: the total units run.
    fn run_shares(&self, of: usize) -> usize {
        (0..of)
            .map(|share| self.share((share, of), true).len())
            .sum()
    }

    /// Which share runs each unit, read by lapping every share of `of` in
    /// containers that pull nothing, so each runs all of its units.
    fn shares_of(&self, of: usize) -> BTreeMap<String, usize> {
        (0..of)
            .flat_map(|share| {
                self.share((share, of), false)
                    .into_iter()
                    .map(move |unit| (unit, share))
            })
            .collect()
    }

    /// A unit added in one commit, its file and its row, at the origin clone.
    fn add_late_unit(&self) {
        let config = std::fs::read_to_string(self.one.join("batten.toml")).expect("the config");
        common::write(&self.one, LATE_UNIT.file, "c.txt\n");
        commit_file(
            &self.one,
            "batten.toml",
            &format!("{config}{}", unit_row(&LATE_UNIT, &self.ledger)),
        );
    }

    /// A reader in a further container: pull, lap, and its outcome.
    fn read(&self) -> Outcome {
        let (dir, state) = self.container();
        let case = format!("{}-{}", self.name, std::process::id());
        let pulled = lap_wired(&dir, &case, (&self.host, &state), &["receipt", "pull"]);
        assert!(pulled.status.success(), "{}", stderr(&pulled));
        let from = ran(&self.ledger, 0).len();
        let before = store_rows(&self.state_git);
        let out = lap_wired(&dir, &case, (&self.host, &state), &["land", "verify"]);
        let mut outcome = measure(&out, &self.ledger, from);
        let gained = store_rows(&self.state_git).difference(&before).count();
        outcome
            .counters
            .insert(String::from("pushed"), gained.to_string());
        add_ran_captures(&mut outcome, &out, &state);
        outcome
    }
}

/// P4: 32 writers publish at once, first to a store with no slot yet,
/// then to the same store holding the first wave. Every writer exits
/// green (one that exhausts the slot bound fails), receive-packs stay
/// within writers × SLOTS, and each wave adds at least one distinct
/// row per writer (each recorded over a file of its own).
#[cfg(target_os = "linux")]
/// P4 over a store that does not yet exist (`existing` false) or one a single
/// earlier publish made (`existing` true): the document's two halves, each a
/// test of its own (CLOUD-2904), under names of its own so the two never
/// share a host or a store.
fn scenario_p4(existing: bool) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{
        ORIGIN_PATH, STATE_PATH, record as mint, state_repo, wired_clone,
    };
    const WRITERS: usize = 32;
    let half = if existing { "existing" } else { "new" };
    let case = format!("p4-{half}-{}", std::process::id());
    let origin = state_repo(&format!("scenario-p4-{half}-origin"));
    let state_git = state_repo(&format!("scenario-p4-{half}"));
    let host = https_host(
        &format!("scenario-p4-{half}"),
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    // THE WRITERS' SETUP AT ONCE (CLOUD-2904): each clones into, and later
    // mints in, a directory and a state of its own, so no writer's setup reads
    // another's. The concurrent publish below is the case's subject and is
    // unchanged; the 32 clones and 64 mints before it ran one after another.
    // ONE CLONE, COPIED (CLOUD-2904): every writer starts as the same wired
    // clone, so the first is built and the rest are file copies of it, each in
    // a directory and a state of its own; what each publishes is its own
    // commit, made below.
    let template = wired_clone(&format!("scenario-p4-{half}-w0"), &host);
    let writers: Vec<(PathBuf, PathBuf)> = (0..WRITERS)
        .map(|n| {
            let dir = if n == 0 {
                template.clone()
            } else {
                let dir = common::scratch(&format!("scenario-p4-{half}-w{n}")).join("one");
                common::copy_tree(&template, &dir);
                dir
            };
            let state = common::scratch(&format!("scenario-p4-{half}-w{n}-state")).join("state");
            (dir, state)
        })
        .collect();
    // EVERY ROW ACROSS THE SLOTS THE STORE HOLDS, by path: listed by the
    // refs that exist, so a store with no slot yet holds none.
    let rows = |bare: &Path| -> usize {
        let slots = common::git_in(
            bare,
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads/batten/store/",
            ],
        );
        let mut paths = BTreeSet::new();
        for name in slots.lines() {
            let listed = common::git_in(bare, &["ls-tree", "-r", "--name-only", name]);
            paths.extend(listed.lines().map(str::to_owned));
        }
        paths.len()
    };
    let mut broken = false;
    // AN EXISTING STORE: one writer publishes alone first, so the measured
    // wave meets a store with its slots already made.
    if existing {
        use batten::capture::StreamedChild as _;
        let (dir, state) = &writers[0];
        commit_file(dir, "own.txt", "the store's first receipt\n");
        mint(dir, state, "verify");
        let first = publish_spawned(dir, &case, (&host, state))
            .streamed_wait()
            .expect("reap the first publish");
        assert!(first.status.success(), "{}", stderr(&first));
    }
    {
        let wave = usize::from(existing);
        std::thread::scope(|scope| {
            for (n, (dir, state)) in writers.iter().enumerate() {
                scope.spawn(move || {
                    commit_file(dir, "own.txt", &format!("writer {n}, wave {wave}\n"));
                    mint(dir, state, "verify");
                });
            }
        });
        let before = rows(&state_git);
        let receive = |host: &crate::common::state_host::Host| {
            host.requests()
                .iter()
                .filter(|target| target.ends_with("/git-receive-pack"))
                .count()
        };
        let pushes = receive(&host);
        let children: Vec<std::process::Child> = writers
            .iter()
            .map(|(dir, state)| publish_spawned(dir, &case, (&host, state)))
            .collect();
        let outputs: Vec<Output> = children
            .into_iter()
            .map(|child| {
                use batten::capture::StreamedChild as _;
                child.streamed_wait().expect("reap a writer")
            })
            .collect();
        let green = outputs.iter().filter(|out| out.status.success()).count();
        // A WRITER'S DECLARED BOUND: a slot per attempt for its rows, and
        // `CAS_TRIES` swaps each on its branch's receipt ref and the mutate ref.
        let bound = WRITERS
            * (usize::from(batten::land::receipts::SLOTS) + 2 * batten::land::receipts::CAS_TRIES);
        broken |= green != WRITERS
            || receive(&host) - pushes > bound
            || rows(&state_git) < before + WRITERS;
    }
    let mut outcome = measured(&[]);
    if broken {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`scenario_p4`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn scenario_p4(_: bool) -> Outcome {
    unreachable!("scenario_p4 holds a unix process boundary")
}

/// P9: a shard pool and an unsharded lap at once. The lap, in a fresh
/// container, is held at `f-a`'s start; meanwhile share 1 of the pool laps
/// `f-b` and publishes. Released, the lap drops `f-b`, which the pool has
/// receipted, and runs only `f-a`: no unit runs twice.
#[cfg(target_os = "linux")]
fn scenario_p9(this: &Case) -> Outcome {
    let pool = Pool::new("p9");
    let (dir, state) = pool.container();
    let case = format!("p9-{}", std::process::id());
    let root = common::scratch(&own(this, "-fifos"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let from = ran(&pool.ledger, 0).len();
    let mut child = lap_held(
        &dir,
        &case,
        ("f-a", false),
        (&report, &go),
        None,
        Some((&pool.host, &state)),
        &[],
    );
    let _ = std::fs::read_to_string(&report).expect("the held unit reports");
    let pooled = pool.share((1, 2), true);
    std::fs::write(&go, "go\n").expect("release the held unit");
    let finished = child.wait().expect("reap the lap");
    let all = ran(&pool.ledger, from);
    let lap_ran: Vec<&String> = all.iter().filter(|unit| !pooled.contains(unit)).collect();
    let duplicated = all.len() - lap_ran.len() - pooled.len();
    let mut outcome = measured(&[]);
    if !finished.success() || duplicated > 0 || lap_ran != [&String::from("f-a")] {
        outcome.broken.insert(String::from("behaviour"));
        outcome.counters.insert(
            String::from("seen"),
            format!(
                "finished={} lap_ran={lap_ran:?} pooled={pooled:?} duplicated={duplicated}",
                finished.success()
            ),
        );
    }
    outcome
}

/// [`scenario_p9`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn scenario_p9(_: &Case) -> Outcome {
    unreachable!("scenario_p9 holds a unix process boundary")
}

/// P7: retention runs during a lap. Branches `old` and `new` lap; a lap on
/// `inflight` is held at `f-b`'s start, `f-a` minted; meanwhile a lap on `cur`
/// runs over a budget one byte under the store's size before `inflight`
/// began. Retention removes least recently used groups, so `old` goes and no
/// group the held lap minted or used does; once it resumes, it runs `f-b`.
#[cfg(target_os = "linux")]
fn scenario_p7(case: &Case) -> Outcome {
    use batten_facts::unit_store::open;
    let (dir, ledger) = fixture(&own(case, ""));
    for (branch, text) in [("old", "old\n"), ("new", "new\n")] {
        common::git_in(&dir, &["checkout", "-qb", branch, "main"]);
        commit_file(&dir, "a.txt", text);
        let out = lap(&dir, "P7");
        assert!(out.status.success(), "{}", stderr(&out));
    }
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let size = open(&store)
        .expect("open the lap's store")
        .stored_bytes()
        .expect("its size");
    // THE HELD LAP, in a worktree of its own on `inflight`, sharing the store.
    let held_dir = dir.with_file_name("p7-inflight");
    common::git_in(
        &dir,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "inflight",
            held_dir.to_str().expect("a path"),
            "main",
        ],
    );
    // BOTH INPUTS CHANGE, so `f-a` runs and mints and `f-b` runs too, and
    // the hold at `f-b`'s start fires: an unchanged `f-b` would answer from
    // the earlier laps and never start.
    common::write(&held_dir, "b.txt", "inflight\n");
    commit_file(&held_dir, "a.txt", "inflight\n");
    let root = common::scratch(&own(case, "-fifos"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("p7-{}", std::process::id());
    let mut child = lap_held(
        &held_dir,
        &case,
        ("f-b", false),
        (&report, &go),
        None,
        None,
        &[],
    );
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    common::git_in(&dir, &["checkout", "-qb", "cur", "main"]);
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    common::write(
        &dir,
        "batten.toml",
        &format!("{config}\n[records]\nbudget = {}\n", size - 1),
    );
    commit_file(&dir, "a.txt", "cur\n");
    let swept = lap(&dir, "P7");
    let groups = open(&store)
        .expect("open the lap's store")
        .groups()
        .expect("its groups");
    std::fs::write(&go, "go\n").expect("release the held unit");
    let resumed = child.wait().expect("reap the held lap");
    common::await_gone_fd(&pidfd);
    let branches: BTreeSet<&str> = groups.keys().map(|(_, branch)| branch.as_str()).collect();
    let mut outcome = engine_counters_outcome(&swept, &ledger);
    if !swept.status.success()
        || !resumed.success()
        || branches.contains("old")
        || !branches.contains("inflight")
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`scenario_p7`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn scenario_p7(_: &Case) -> Outcome {
    unreachable!("scenario_p7 holds a unix process boundary")
}

/// A lap's engine counters and nothing else: what a case that asserts only
/// behaviour measured.
#[cfg(target_os = "linux")]
fn engine_counters_outcome(out: &Output, _ledger: &Path) -> Outcome {
    Outcome {
        counters: engine_counters(out),
        broken: BTreeSet::new(),
    }
}

/// Add to `outcome` the counter lines of every node the lap RAN, read from
/// its captured stderr under `state`. A node that runs keeps its own stream
/// behind a handle (`stderr:<digest>` on its graph line), so its counters
/// never reach the lap's stderr; a hit streams its own and is not read again.
fn add_ran_captures(outcome: &mut Outcome, out: &Output, state: &Path) {
    let text = stderr(out);
    let ran: BTreeSet<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("stage "))
        .filter_map(|rest| {
            let mut words = rest.split_whitespace();
            let unit = words.next()?;
            (words.next()? == "ran").then_some(unit)
        })
        .collect();
    // ONE READ PER HANDLE: a node's line is printed when it ends and again in
    // its group's list, and a capture read twice counts its keys twice.
    let handles: BTreeSet<&str> = text
        .lines()
        .filter(|line| {
            line.strip_prefix("step graph: ok lap ")
                .or_else(|| line.strip_prefix("step graph: red lap "))
                .and_then(|rest| rest.split_whitespace().next())
                .is_some_and(|unit| ran.contains(unit))
        })
        .filter_map(|line| line.split("stderr:").nth(1))
        .map(|rest| rest.split([',', ' ']).next().unwrap_or(rest))
        .collect();
    for handle in handles {
        let Some(capture) = find_file(state, &format!("stderr-{handle}")) else {
            continue;
        };
        let captured = std::fs::read_to_string(capture).unwrap_or_default();
        // A CAPTURE THE LAP ALREADY STREAMED IS NOT COUNTED AGAIN: where a run
        // node's counter lines reach the lap's own stream, `engine_counters`
        // summed them there, and adding the capture doubled every one.
        let streamed: BTreeSet<&str> = text.lines().map(str::trim).collect();
        if captured
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("step counters "))
            .all(|line| streamed.contains(line))
        {
            continue;
        }
        for (name, value) in captured
            .lines()
            .filter_map(|line| line.trim().strip_prefix("step counters "))
            .flat_map(str::split_whitespace)
            .filter_map(|pair| pair.split_once('='))
        {
            let Ok(add) = value.parse::<u64>() else {
                continue;
            };
            let held = outcome
                .counters
                .get(name)
                .and_then(|held| held.parse::<u64>().ok())
                .unwrap_or(0);
            outcome
                .counters
                .insert(name.to_owned(), (held + add).to_string());
        }
    }
}

/// The first file named `name` under `dir`, searched depth first.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|file| file == name) {
            return Some(path);
        }
    }
    None
}

/// A rebuilt engine: the built `batten` copied under `root` with bytes
/// appended, so it runs as the same scheme and is another file on disk.
#[cfg(target_os = "linux")]
fn rebuilt_engine(root: &Path) -> PathBuf {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    let dir = root.join("rebuilt");
    std::fs::create_dir_all(&dir).expect("make the rebuilt engine's directory");
    let to = dir.join("batten");
    std::fs::copy(common::batten_exe(), &to).expect("copy the engine");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&to)
        .and_then(|mut file| file.write_all(b"\nanother build\n"))
        .expect("make it another build");
    std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))
        .expect("keep it executable");
    to
}

/// The `LAND_VERIFY` that runs a lap's graph on [`rebuilt_engine`].
#[cfg(target_os = "linux")]
fn rebuilt_verify(root: &Path) -> String {
    format!("{} step graph run lap", rebuilt_engine(root).display())
}

/// [`rebuilt_verify`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn rebuilt_verify(_: &Path) -> String {
    unreachable!("rebuilt_verify holds a unix process boundary")
}

/// C9, G9: a green lap, then the same container laps on a rebuilt engine of
/// the same scheme: no key names the engine, so nothing runs.
#[cfg(target_os = "linux")]
fn engine_rebuilt(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    let engine = rebuilt_engine(&common::scratch(&own(case, "-engine")));
    let verify = format!("{} step graph run lap", engine.display());
    let from = ran(&ledger, 0).len();
    let out = lap_env(&dir, &case.id, engine.parent(), &[("LAND_VERIFY", &verify)]);
    measure(&out, &ledger, from)
}

/// [`engine_rebuilt`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn engine_rebuilt(_: &Case) -> Outcome {
    unreachable!("engine_rebuilt holds a unix process boundary")
}

fn measure(out: &Output, ledger: &Path, from: usize) -> Outcome {
    let mut counters = engine_counters(out);
    counters.insert(String::from("ran"), ran(ledger, from).len().to_string());
    let mut outcome = Outcome {
        counters,
        broken: BTreeSet::new(),
    };
    // A RUN NODE'S COUNTERS ARE THE LAP'S TOO: they sit in its capture under
    // the state root every unwired lap shares.
    add_ran_captures(&mut outcome, out, common::scratch_state_root());
    outcome
}

/// The scratch name `case` owns, with `suffix`: built from the case's id, so
/// no two cases reach one directory (`scratch_names`).
fn own(case: &Case, suffix: &str) -> String {
    format!("scenario-{}{suffix}", case.id.to_lowercase())
}

/// A6: a lap killed after `j = 1` of `n = 2` units, at concurrency 1 (`f-b`
/// waits on `f-a`), held at `f-b`'s start; the same container laps again and
/// runs only the unit the killed lap had not finished.
#[cfg(target_os = "linux")]
fn killed_after_one(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("{}-{}", case.id, std::process::id());
    let mut child = lap_held(&dir, &mark, ("f-b", false), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    let from = ran(&ledger, 0).len();
    let again = lap(&dir, &mark);
    common::await_gone_fd(&pidfd);
    measure(&again, &ledger, from)
}

/// [`killed_after_one`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn killed_after_one(_: &Case) -> Outcome {
    unreachable!("killed_after_one holds a unix process boundary")
}

/// V2: revoke the engine build that minted the lap's receipts; exactly its
/// receipts go, and the next lap runs every unit only it had receipted, here
/// both.
fn revoked_build(case: &Case) -> Outcome {
    use batten_facts::unit_store::{STEP, minted_by, open};
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, case.id.as_str());
    assert!(first.status.success(), "{}", stderr(&first));
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let build = open(&store)
        .ok()
        .and_then(|units| units.scan(STEP).ok())
        .and_then(|rows| {
            rows.iter()
                .find_map(|row| minted_by(&row.minter).map(str::to_owned))
        })
        .unwrap_or_default();
    let revoked = common::batten()
        .args(["receipt", "revoke", &build])
        .current_dir(&dir)
        .streamed_output()
        .expect("run receipt revoke");
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, case.id.as_str()), &ledger, from);
    if build.is_empty() || !revoked.status.success() {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("build"), build.clone());
        outcome
            .counters
            .insert(String::from("revoke_stderr"), stderr(&revoked));
    }
    outcome
}

/// A6b: as A6, the lap killed at `f-b`'s start in one container, published
/// through the state repository as it minted; a fresh container, its own clone
/// and state, pulls and laps. `f-b` runs, and `f-a` runs again only if its
/// receipt's push was still in flight at the kill.
#[cfg(target_os = "linux")]
fn killed_then_fresh(case: &Case) -> Outcome {
    use crate::common::StateHome as _;
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second};
    let name = own(case, "");
    let origin = state_repo(&own(case, "-origin"));
    let state_git = state_repo(&name);
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name(format!("ledger-{name}"));
    units_into(&one, &ledger);
    let states = (
        common::scratch(&own(case, "-state-1")).join("state"),
        common::scratch(&own(case, "-state-2")).join("state"),
    );
    let root = common::scratch(&own(case, "-fifo"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("{}-{}", case.id, std::process::id());
    let mut command = common::batten();
    command
        .args(["land", "verify"])
        .env(MARK, &mark)
        .env(
            "LAND_VERIFY",
            format!("{} step graph run lap", common::batten_exe()),
        )
        .env(batten::session::STATE_REPO_ENV, STATE_PATH)
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("CONFORMANCE_HOLD", "f-b")
        .env("CONFORMANCE_REPORT", &report)
        .env("CONFORMANCE_GO", &go)
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .current_dir(&one)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = command.state_dir(&states.0).spawn().expect("start the lap");
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    common::await_gone_fd(&pidfd);
    // "AFTER `j` OF `n` UNITS PUSHED" (A6b's given): the kill lands while the
    // drain may still hold f-a's closed record, which then reached the fresh
    // container owed and was closed again there (records=2). What the killed
    // container holds is published before the fresh one pulls, so the setup
    // is the one the case states, every run.
    let published = lap_wired(&one, &mark, (&host, &states.0), &["receipt", "publish"]);
    assert!(published.status.code().is_some(), "{}", stderr(&published));
    let two = wired_second(&name, &one, &host);
    let pulled = lap_wired(&two, &mark, (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    // WHAT THE FRESH CONTAINER RECEIVED: the step records the pull brought,
    // and the branch each names, so a second record in this container reads
    // as unpublished (none here) or as another branch's (named here).
    let pulled_records: Vec<String> =
        batten_facts::unit_store::open(&two.join(".git").join("batten-records").join("units.redb"))
            .ok()
            .and_then(|units| units.scan(batten_facts::unit_store::STEP_AT_COMMIT).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|row| {
                format!(
                    "[{}] {}",
                    String::from_utf8_lossy(&row.key).replace('\0', "|"),
                    String::from_utf8_lossy(&row.value).replace('\n', ";")
                )
            })
            .collect();
    let from = ran(&ledger, 0).len();
    let verified = lap_wired(&two, &mark, (&host, &states.1), &["land", "verify"]);
    let mut outcome = measure(&verified, &ledger, from);
    outcome
        .counters
        .insert(String::from("pulled_records"), pulled_records.join(","));
    outcome.counters.insert(
        String::from("fresh_branch"),
        common::git_in(&two, &["branch", "--show-current"]),
    );
    let ran_now = ran(&ledger, from);
    // `n − j ≤ ran ≤ n − j` + the units whose push was in flight at the
    // kill: here 1 or 2, and `f-b`, never run by the killed lap, among them.
    if !(1..=2).contains(&ran_now.len()) || !ran_now.iter().any(|step| step == "f-b") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`killed_then_fresh`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn killed_then_fresh(_: &Case) -> Outcome {
    unreachable!("killed_then_fresh holds a unix process boundary")
}

/// V1: every receipt a lap minted names the engine build and the judging tool
/// that minted it, read straight from the lap's store.
fn minted_names_its_minter(case: &Case) -> Outcome {
    use batten_facts::unit_store::{STEP, open};
    let (dir, ledger) = fixture(&own(case, ""));
    let out = lap(&dir, case.id.as_str());
    let mut outcome = measure(&out, &ledger, 0);
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let rows = open(&store).ok().and_then(|units| units.scan(STEP).ok());
    let unnamed = rows.as_ref().map_or(usize::MAX, |rows| {
        rows.iter()
            .filter(|row| !(row.minter.starts_with("engine ") && row.minter.contains(" tool ")))
            .count()
    });
    if rows.as_ref().is_none_or(Vec::is_empty) || unnamed != 0 {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// E8 and E9's store: groups on `old`, then `new`, are written with no
/// budget; then `cur` commits a budget one byte under the store's size and
/// laps, so its entry removes least recently used groups until the store fits.
/// The fixture, its ledger, and the groups' stamps before and after.
fn pruned_to_cur(case: &Case) -> (PathBuf, PathBuf, Stamps, Stamps) {
    pruned_to_cur_at(case, "", None)
}

/// [`pruned_to_cur`] in scratch `suffix`, with `skew` (T7): each commit dated
/// by it, and every store file's times set to `0` (the epoch) before the
/// `cur` lap, so a removal that read a file or commit time would differ.
fn pruned_to_cur_at(
    case: &Case,
    suffix: &str,
    skew: Option<[&str; 3]>,
) -> (PathBuf, PathBuf, Stamps, Stamps) {
    use batten_facts::unit_store::open;
    let (dir, ledger) = fixture(&own(case, suffix));
    let dated = |text: &str, path: &str, at: usize| match skew {
        Some(dates) => commit_dated(&dir, path, text, dates[at]),
        None => commit_file(&dir, path, text),
    };
    for (at, (branch, text)) in [("old", "old\n"), ("new", "new\n")].into_iter().enumerate() {
        common::git_in(&dir, &["checkout", "-qb", branch, "main"]);
        dated(text, "a.txt", at);
        let out = lap(&dir, case.id.as_str());
        assert!(out.status.success(), "{}", stderr(&out));
    }
    let store = dir.join(".git").join("batten-records").join("units.redb");
    let (size, before) = {
        let units = open(&store).expect("open the lap's store");
        (
            units.stored_bytes().expect("its size"),
            units.groups().expect("its groups"),
        )
    };
    common::git_in(&dir, &["checkout", "-qb", "cur", "main"]);
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    common::write(
        &dir,
        "batten.toml",
        &format!("{config}\n[records]\nbudget = {}\n", size - 1),
    );
    dated("cur\n", "a.txt", 2);
    if skew.is_some() {
        epoch_times(&dir.join(".git").join("batten-records"));
    }
    let out = lap(&dir, case.id.as_str());
    assert!(out.status.success(), "{}", stderr(&out));
    let after = open(&store)
        .expect("open the lap's store")
        .groups()
        .expect("its groups");
    (dir, ledger, before, after)
}

/// Commit `path` holding `text` with author and committer date `date`.
fn commit_dated(dir: &Path, path: &str, text: &str, date: &str) {
    common::write(dir, path, text);
    common::git_in(dir, &["add", "-A"]);
    let out = common::git_command(dir, &["commit", "-qm", path])
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .streamed_output()
        .expect("run git commit");
    assert!(out.status.success(), "commit {path} dated {date}");
}

/// Set every file under `root` to access and modify time `0`, the epoch.
fn epoch_times(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            epoch_times(&path);
        } else if let Ok(file) = std::fs::File::options().write(true).open(&path) {
            let epoch = std::time::SystemTime::UNIX_EPOCH;
            let times = std::fs::FileTimes::new()
                .set_accessed(epoch)
                .set_modified(epoch);
            file.set_times(times).expect("set the file's times");
        }
    }
}

/// T7: the same over-budget history with times agreed and with every commit
/// and store file time skewed. Retention removes the same groups either way,
/// and a second lap on `cur` runs nothing, so no kept record lost a receipt.
fn skewed_times(case: &Case) -> Outcome {
    let (_, _, before, agreed) = pruned_to_cur_at(case, "-agreed", None);
    let (dir, ledger, skewed_before, skewed) = pruned_to_cur_at(
        case,
        "-skewed",
        Some(["@4102444800 +0000", "@1 +0000", "@2000000000 +0000"]),
    );
    let gone = |before: &Stamps, after: &Stamps| -> Vec<(String, String)> {
        before
            .keys()
            .filter(|group| !after.contains_key(*group))
            .cloned()
            .collect()
    };
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, case.id.as_str()), &ledger, from);
    if gone(&before, &agreed) != gone(&skewed_before, &skewed) || !ran(&ledger, from).is_empty() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// A store's (step, branch) groups and their recency stamps.
type Stamps = BTreeMap<(String, String), u64>;

/// E8: the store goes over budget. Some group goes; every group that went is
/// older than every group of before that stayed; and a second lap on `cur`
/// runs nothing, so no receipt a kept record names was removed.
fn over_budget(case: &Case) -> Outcome {
    let (dir, ledger, before, after) = pruned_to_cur(case);
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, case.id.as_str()), &ledger, from);
    let (gone, kept): (Vec<u64>, Vec<u64>) = {
        let gone = before
            .iter()
            .filter(|(group, _)| !after.contains_key(*group))
            .map(|(_, stamp)| *stamp)
            .collect();
        let kept = before
            .iter()
            .filter(|(group, _)| after.contains_key(*group))
            .map(|(_, stamp)| *stamp)
            .collect();
        (gone, kept)
    };
    let oldest_first = gone.iter().max() < kept.iter().min() || kept.is_empty();
    if gone.is_empty() || !oldest_first {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// E9: a branch cut from `old`'s commit, after E8 removed the least recently
/// used groups: every unit not run re-executes to the lap's verdict, so no
/// skip leans on a removed record.
fn cut_from_pruned(case: &Case) -> Outcome {
    let (dir, ledger, _, _) = pruned_to_cur(case);
    common::git_in(&dir, &["checkout", "-qb", "again", "old"]);
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, case.id.as_str());
    let mut outcome = measure(&out, &ledger, from);
    let ran_now = ran(&ledger, from);
    let not_run: Vec<&Unit> = UNITS
        .iter()
        .filter(|unit| !ran_now.iter().any(|step| step == unit.step))
        .collect();
    if sound(&dir, out.status.success(), &not_run).is_err() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// E7: after E6's landing, every file time in the store and every commit date
/// the store's records name is a year back, the store under a budget; a new
/// branch off the target. Retention goes by recency stamp, never by age, so
/// nothing is pruned and nothing runs. A remove-by-age engine prunes here.
fn aged_a_year(case: &Case) -> Outcome {
    const YEAR_AGO: &str = "2025-12-05T00:00:00Z";
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    common::write(
        &dir,
        "batten.toml",
        &format!("{config}\n[records]\nbudget = 1099511627776\n"),
    );
    let dated = |args: &[&str]| {
        let out = common::git_command(&dir, args)
            .env("GIT_AUTHOR_DATE", YEAR_AGO)
            .env("GIT_COMMITTER_DATE", YEAR_AGO)
            .streamed_output()
            .expect("run git");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    dated(&["add", "-A"]);
    dated(&["commit", "-qm", "a budget, a year back"]);
    common::git_in(&dir, &["checkout", "-qb", "feature"]);
    common::write(&dir, "a.txt", "a, changed on the branch\n");
    dated(&["add", "-A"]);
    dated(&["commit", "-qm", "a branch commit, a year back"]);
    let first = lap(&dir, case.id.as_str());
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    common::git_in(&dir, &["merge", "-q", "--ff-only", "feature"]);
    let second = lap(&dir, case.id.as_str());
    assert!(second.status.success(), "{}", stderr(&second));
    backdate(&dir.join(".git").join("batten-records"));
    common::git_in(&dir, &["checkout", "-qb", "next"]);
    let from = ran(&ledger, 0).len();
    measure(&lap(&dir, case.id.as_str()), &ledger, from)
}

/// Every file under `root` given modification and access times a year back.
fn backdate(root: &Path) {
    // 2025-12-05T00:00:00Z, a fixed instant: the harness reads no clock.
    let year_ago = std::time::UNIX_EPOCH + std::time::Duration::from_hours(490_248);
    let times = std::fs::FileTimes::new()
        .set_accessed(year_ago)
        .set_modified(year_ago);
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(
                std::fs::read_dir(&path)
                    .expect("read the store directory")
                    .map(|entry| entry.expect("an entry").path()),
            );
        } else {
            std::fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_times(times))
                .expect("backdate a store file");
        }
    }
}

/// A store's rows by table: each row's key and value.
type TableRows = BTreeMap<String, Vec<(Vec<u8>, Vec<u8>)>>;

/// Every row of every table but the recency stamps, by table: what a lap
/// wrote, beyond the groups it used.
fn rows_but_stamps(store: &Path) -> TableRows {
    use batten_facts::unit_store::{GROUP, TABLES, open};
    let units = open(store).expect("open the lap's store");
    TABLES
        .iter()
        .filter(|table| **table != GROUP)
        .map(|table| {
            let rows = units
                .scan(table)
                .unwrap_or_default()
                .into_iter()
                .map(|row| (row.key, row.value))
                .collect();
            ((*table).to_owned(), rows)
        })
        .collect()
}

/// E10: three rounds, each a lap on `b` that writes records and then a
/// zero-change lap on `a`. Each of `a`'s laps writes no row but a recency stamp,
/// and stamps only groups of `a`; asserted per lap, never as a total. Then a
/// lap over budget on a third branch removes `b`'s older groups before any of
/// `a`'s.
fn three_idle_laps(case: &Case) -> Outcome {
    use batten_facts::unit_store::open;
    let id = case.id.as_str();
    let (dir, ledger) = fixture(&own(case, ""));
    let store = dir.join(".git").join("batten-records").join("units.redb");
    common::git_in(&dir, &["checkout", "-qb", "a"]);
    commit_file(&dir, "a.txt", "on a\n");
    assert!(lap(&dir, id).status.success());
    common::git_in(&dir, &["checkout", "-qb", "b", "main"]);
    let mut broken: Vec<String> = Vec::new();
    let mut last = Outcome::default();
    for round in 0..3 {
        common::git_in(&dir, &["checkout", "-q", "b"]);
        commit_file(&dir, "a.txt", &format!("b, round {round}\n"));
        assert!(lap(&dir, id).status.success());
        common::git_in(&dir, &["checkout", "-q", "a"]);
        let rows_before = rows_but_stamps(&store);
        let stamps_before = open(&store).expect("open").groups().expect("groups");
        let from = ran(&ledger, 0).len();
        last = measure(&lap(&dir, id), &ledger, from);
        let stamps_after = open(&store).expect("open").groups().expect("groups");
        let restamped: Vec<&(String, String)> = stamps_after
            .iter()
            .filter(|(group, stamp)| stamps_before.get(*group) != Some(*stamp))
            .map(|(group, _)| group)
            .collect();
        let rows_after = rows_but_stamps(&store);
        let written: Vec<&String> = rows_after
            .iter()
            .filter(|(table, rows)| rows_before.get(*table) != Some(*rows))
            .map(|(table, _)| table)
            .collect();
        if !written.is_empty() {
            broken.push(format!("lap {round} wrote rows of {written:?}"));
        }
        if restamped.is_empty() {
            broken.push(format!("lap {round} stamped nothing"));
        }
        if restamped.iter().any(|(_, branch)| branch != "a") {
            broken.push(format!("lap {round} stamped {restamped:?}"));
        }
    }
    let size = open(&store).expect("open").stored_bytes().expect("size");
    let before = open(&store).expect("open").groups().expect("groups");
    common::git_in(&dir, &["checkout", "-qb", "c", "main"]);
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    common::write(
        &dir,
        "batten.toml",
        &format!("{config}\n[records]\nbudget = {}\n", size - 1),
    );
    commit_file(&dir, "a.txt", "on c\n");
    assert!(lap(&dir, id).status.success());
    let after = open(&store).expect("open").groups().expect("groups");
    let gone_of = |branch: &str| {
        before
            .keys()
            .filter(|g| g.1 == branch && !after.contains_key(*g))
            .count()
    };
    let left_of = |branch: &str| {
        before
            .keys()
            .filter(|g| g.1 == branch && after.contains_key(*g))
            .count()
    };
    if gone_of("a") + gone_of("b") == 0 || (gone_of("a") > 0 && left_of("b") > 0) {
        broken.push(format!("over budget: before {before:?}, after {after:?}"));
    }
    if !broken.is_empty() {
        last.broken
            .insert(format!("behaviour: {}", broken.join("; ")));
    }
    last
}

/// The `A2` arm of [`scenario`], out of line for the length limit.
fn scenario_a2(case: &Case) -> Outcome {
    scenario_a2_with(case, &[])
}

/// [`scenario_a2`], the fresh container's lap run with `envs` set.
fn scenario_a2_with(case: &Case, envs: &[(&str, &str)]) -> Outcome {
    scenario_a2_over(case, envs, ("", &[]), |_, _| {}, |_, _| {})
}

/// [`scenario_a2_with`], with `extend` applied to the first container's
/// checkout after its units are committed: F5's 2,000 commits and 79 steps.
fn scenario_a2_over(
    case: &Case,
    envs: &[(&str, &str)],
    (label, how): (&str, &[&str]),
    extend: impl FnOnce(&Path, &Path),
    before_measure: impl FnOnce(&Path, &Path),
) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{
        ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second, wired_second_as,
    };
    let tag = |suffix: &str| own(case, &format!("{label}{suffix}"));
    let origin = state_repo(&tag("-origin"));
    let state_git = state_repo(&tag(""));
    let host = https_host(
        &tag(""),
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&tag(""), &host);
    let ledger = one.with_file_name("ledger-a2");
    units_into(&one, &ledger);
    extend(&one, &ledger);
    let states = (
        common::scratch(&tag("-state-1")).join("state"),
        common::scratch(&tag("-state-2")).join("state"),
    );
    let first = lap_wired(&one, "A2", (&host, &states.0), &["land", "verify"]);
    assert!(
        first.status.success(),
        "{}{}{}",
        common::stdout(&first),
        stderr(&first),
        verdict_lines(&stderr(&first))
    );
    let published = lap_wired(&one, "A2", (&host, &states.0), &["receipt", "publish"]);
    assert!(published.status.code().is_some(), "{}", stderr(&published));
    let two = if how.is_empty() {
        wired_second(&tag(""), &one, &host)
    } else {
        wired_second_as(&tag(""), &one, &host, how)
    };
    let pulled = lap_wired(&two, "A2", (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    before_measure(&two, &state_git);
    let from = ran(&ledger, 0).len();
    let held = objects_in(&two);
    // `compiles` AND `pushed` AS A1 MEASURES THEM (F5 is "as A2", A2 "as A1"):
    // a rustc shim's ledger on PATH, and the rows the store gained.
    let compiles = ledger.with_file_name("compiles-a2");
    let shim = rustc_shim(&ledger.with_file_name("shim-root-a2"), &compiles);
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        [shim, bin]
            .into_iter()
            .chain(std::env::split_paths(&inherited)),
    )
    .expect("join PATH");
    let path = path.to_string_lossy().into_owned();
    let mut with_path = vec![("PATH", path.as_str())];
    with_path.extend_from_slice(envs);
    let compiled_before = shim_lines(&compiles);
    let rows_before = store_rows(&state_git);
    let mut outcome = measure(
        &lap_wired_env(
            &two,
            "A2",
            (&host, &states.1),
            &["land", "verify"],
            &with_path,
        ),
        &ledger,
        from,
    );
    outcome.counters.insert(
        String::from("compiles"),
        (shim_lines(&compiles) - compiled_before).to_string(),
    );
    outcome.counters.insert(
        String::from("pushed"),
        store_rows(&state_git)
            .difference(&rows_before)
            .count()
            .to_string(),
    );
    // OBJECTS THE MEASURED LAP BROUGHT INTO THE CLONE (E11): a partial clone
    // fetches what it lacks on demand, so its lap must stay within a bound.
    outcome.counters.insert(
        String::from("objects"),
        objects_in(&two).saturating_sub(held).to_string(),
    );
    outcome
}

/// The refusal and error lines of the captured view a lap's stderr points
/// at (`read <path>`), inlined while the fixture's scratch still stands: a
/// failure message that only names a file in reaped scratch says nothing.
fn verdict_lines(stderr: &str) -> String {
    stderr
        .split_whitespace()
        .filter(|word| {
            std::path::Path::new(word)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        })
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .flat_map(|view| {
            view.lines()
                .filter(|line| {
                    ["deny", "error", "unexported", "red ", "refus", "below"]
                        .iter()
                        .any(|mark| line.contains(mark))
                })
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .take(40)
        .fold(String::new(), |mut all, line| {
            all.push('\n');
            all.push_str(&line);
            all
        })
}

/// The objects `dir`'s repository holds, loose and packed.
fn objects_in(dir: &Path) -> u64 {
    common::git_in(dir, &["count-objects", "-v"])
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(": ")?;
            matches!(name, "count" | "in-pack").then(|| value.trim().parse::<u64>().ok())?
        })
        .sum()
}

/// The `T1` arm of [`scenario`], out of line for the length limit.
#[cfg(target_os = "linux")]
fn scenario_t1(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go, record) = (root.join("report"), root.join("go"), root.join("record"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("scenario-t1-{}", std::process::id());
    let mut child = lap_held(
        &dir,
        &mark,
        ("f-b", false),
        (&report, &go),
        Some(&record),
        None,
        &[],
    );
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    // THE LAP RECORD, as T1's text and its siblings T2/T3 read it: the held
    // unit's own `step run` prints its counters on stderr after the lap wrote
    // the wait, so stderr's last line is that child's, never the lap's. Ruled
    // 6 Dec (lander): the stderr conjunct asserted more than the case states.
    let lap_last = lap_record_last(&dir).unwrap_or_default();
    let named = lap_last == "wait step f-b";
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the held unit");
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    common::await_gone_fd(&pidfd);
    let from = ran(&ledger, 0).len();
    let mut outcome = measure(&lap(&dir, &mark), &ledger, from);
    if !named {
        outcome.counters.insert(String::from("lap_last"), lap_last);
    }
    if !named || ran(&ledger, from) != ["f-b"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`scenario_t1`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn scenario_t1(_: &Case) -> Outcome {
    unreachable!("scenario_t1 holds a unix process boundary")
}

/// E6 and E7: a branch commit is lapped, main fast-forwards onto it, and a new
/// branch is cut from the target. E6 measures the lap on the target and the
/// one off it; E7 only the one off it. E7's "the clock advances a year" is no
/// step: retention is least recently used by step and branch, and reads no clock.
fn landed_then_branched(case: &Case, measure_target: bool) -> Outcome {
    let id = case.id.as_str();
    let (dir, ledger) = fixture(&own(case, ""));
    common::git_in(&dir, &["checkout", "-qb", "feature"]);
    commit_file(&dir, "a.txt", "a, changed on the branch\n");
    let first = lap(&dir, id);
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    common::git_in(&dir, &["merge", "-q", "--ff-only", "feature"]);
    let from = ran(&ledger, 0).len();
    let on_target = measure(&lap(&dir, id), &ledger, from);
    common::git_in(&dir, &["checkout", "-qb", "next"]);
    let from = ran(&ledger, 0).len();
    let off_target = measure(&lap(&dir, id), &ledger, from);
    if measure_target {
        both(&on_target, &off_target)
    } else {
        off_target
    }
}

/// Two laps a case asserts together ("both `ran=0`"): a counter both
/// report with one value keeps it; one they disagree on, or only one reports,
/// is reported as the pair, so it can never compare equal to a stated value.
fn both(first: &Outcome, second: &Outcome) -> Outcome {
    let names: BTreeSet<&String> = first
        .counters
        .keys()
        .chain(second.counters.keys())
        .collect();
    let counters = names
        .into_iter()
        .map(|name| {
            let (a, b) = (first.counters.get(name), second.counters.get(name));
            let value = if a == b {
                a.cloned().unwrap_or_default()
            } else {
                format!("{a:?}/{b:?}")
            };
            (name.clone(), value)
        })
        .collect();
    Outcome {
        counters,
        broken: first.broken.union(&second.broken).cloned().collect(),
    }
}

/// A green lap at H, then `change` applied to the fixture, then the lap whose
/// counters are measured.
fn after_change(case: &Case, change: impl FnOnce(&Path)) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    change(&dir);
    let from = ran(&ledger, 0).len();
    measure(&lap(&dir, &case.id), &ledger, from)
}

/// A fixture whose first row also declares a `judge` tool printing a value
/// file outside the tree, after one green lap: the checkout, its ledger, and
/// the value file, which stands for a remote value the step reads.
fn tooled(case: &Case) -> (PathBuf, PathBuf, PathBuf) {
    let (dir, ledger) = fixture(&own(case, ""));
    let value = ledger.with_file_name("judge-value");
    std::fs::write(&value, "value 1\n").expect("write the value");
    let judge = version_tool(&ledger.with_file_name("judge-root"), &value);
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let probe = r#"tools = [["batten", "step", "config", "--", "version"]"#;
    let declaring = format!(
        r#"tools = [["batten", "step", "config", "--", "version"], [{:?}, "--version"]"#,
        judge.display().to_string()
    );
    assert!(config.contains(probe), "the fixture's rows carry the probe");
    commit_file(&dir, "batten.toml", &config.replacen(probe, &declaring, 1));
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    (dir, ledger, value)
}

/// A green lap on branch `feature` cut from `main`, then `main` moved by
/// `advance` with HEAD unchanged, then the lap on `feature` whose counters
/// are measured.
fn after_target_moves(case: &Case, advance: impl FnOnce(&Path)) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    target_is_main(&dir);
    common::git_in(&dir, &["checkout", "-q", "-b", "feature"]);
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    common::git_in(&dir, &["checkout", "-q", "main"]);
    advance(&dir);
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    common::git_in(&dir, &["checkout", "-q", "feature"]);
    let from = ran(&ledger, 0).len();
    measure(&lap(&dir, &case.id), &ledger, from)
}

/// `origin/main`, the lap's target, published at `main` and named by
/// `origin/HEAD`, as [`rebased_onto_lapped_target`] sets it.
fn target_is_main(dir: &Path) {
    common::git_in(dir, &["update-ref", "refs/remotes/origin/main", "main"]);
    common::git_in(
        dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
}

/// `f-b` made red at a commit where it still has an input: its file replaced
/// by a directory holding one file, so the unit's read fails while its
/// pathspec still names a tracked path. A REMOVED FILE WOULD KEY NOTHING
/// (`step.rs`: a set that resolves to nothing keys nothing), so the unit
/// would run on every lap and never be answered red.
fn red_but_keyed(dir: &Path) {
    common::git_in(dir, &["rm", "-q", UNITS[1].file]);
    common::write(dir, &format!("{}/x", UNITS[1].file), "x\n");
    common::git_in(dir, &["add", "-A"]);
    common::git_in(dir, &["commit", "-qm", "f-b reads a directory"]);
}

/// A red lap at H, `f-b` red but keyed ([`red_but_keyed`]), then `change`,
/// then the lap whose counters are measured; `behaviour` is broken unless
/// exactly `expect` ran.
fn after_red(case: &Case, change: impl FnOnce(&Path), expect: &[&str], stays_red: bool) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    red_but_keyed(&dir);
    let first = lap(&dir, &case.id);
    assert!(!first.status.success(), "f-b is red at H");
    change(&dir);
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    // `ran` judges how many ran; behaviour judges only what it cannot see:
    // the right count of the wrong units, and a step that should stay red.
    if (ran_now.len() == expect.len() && ran_now != expect) || (stays_red && out.status.success()) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`after_change`] over a fixture that also carries `unit`'s row and the
/// `seed` files, committed together before the green lap; `behaviour` is
/// broken unless `unit` alone runs on the measured lap.
fn with_unit(
    case: &Case,
    unit: &Unit,
    seed: &[(&str, &str)],
    change: impl FnOnce(&Path),
) -> Outcome {
    with_unit_then(case, unit, seed, change, |_, _| true)
}

/// [`with_unit`], then `then` over the fixture and its ledger once the
/// measured lap is done; `behaviour` is broken where it answers false.
fn with_unit_then(
    case: &Case,
    unit: &Unit,
    seed: &[(&str, &str)],
    change: impl FnOnce(&Path),
    then: impl FnOnce(&Path, &Path) -> bool,
) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    for (path, text) in seed {
        common::write(&dir, path, text);
    }
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    commit_file(
        &dir,
        "batten.toml",
        &format!("{config}{}", unit_row(unit, &ledger)),
    );
    let first = lap(&dir, &case.id);
    assert!(first.status.success(), "{}", stderr(&first));
    change(&dir);
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, &case.id);
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [unit.step] || !then(&dir, &ledger) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`after_change`] where the change is `edit` applied to the fixture's
/// `batten.toml`, committed.
fn after_config(case: &Case, edit: impl FnOnce(&str) -> String) -> Outcome {
    after_change(case, |dir| {
        let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
        commit_file(dir, "batten.toml", &edit(&config));
    })
}

/// `outcome`, with `behaviour` broken unless exactly `units` units ran.
fn ran_exactly(mut outcome: Outcome, units: usize) -> Outcome {
    if outcome.counters.get("ran") != Some(&units.to_string()) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// `path` written with `text` in the repository at `dir` and committed.
fn commit_file(dir: &Path, path: &str, text: &str) {
    common::write(dir, path, text);
    common::git_in(dir, &["add", "-A"]);
    common::git_in(dir, &["commit", "-qm", path]);
}

/// How many invocations the `rustc` shim's ledger holds.
fn shim_lines(ledger: &Path) -> usize {
    std::fs::read_to_string(ledger).map_or(0, |text| text.lines().count())
}

// --- the harness's own cases ---------------------------------------------

/// The steps one fixture lap runs or answers: one per unit.
const FIXTURE_STEPS: u64 = 2;

/// Each case in `ids` run, as `land corpus` reads a fixture: `case <id>
/// steps=N keys=N diffs=N records=N pushed=N minted=N`, its lap's own
/// counters (CLOUD-3123).
fn corpus_lines(ids: &[&str]) -> Vec<String> {
    let all = cases();
    ids.iter()
        .filter_map(|id| all.case.iter().find(|case| case.id == *id))
        .map(|case| {
            let outcome = scenario(case);
            let n = |name: &str| {
                outcome
                    .counters
                    .get(name)
                    .map_or("0", String::as_str)
                    .to_owned()
            };
            format!(
                "case {} steps={FIXTURE_STEPS} keys={} diffs={} records={} pushed={} minted={}",
                case.id,
                n("keys"),
                n("diffs"),
                n("records"),
                n("pushed"),
                n("minted")
            )
        })
        .collect()
}

/// THE CONSUMER'S FIXTURE RUNNER (CLOUD-3123), the `lap:corpus` row's: runs
/// the cases `land corpus` names in `BATTEN_CORPUS_CASES` and writes one line
/// each to `BATTEN_CORPUS_OUT`. Named no case, it runs none.
///
/// Fails by: a named case not answered with exactly one line.
#[test]
fn corpus_fixtures() {
    let named = std::env::var(batten::lap_corpus::CASES_ENV).unwrap_or_default();
    let ids: Vec<&str> = named.split_whitespace().collect();
    let lines = corpus_lines(&ids);
    assert_eq!(lines.len(), ids.len(), "one line per named case: {ids:?}");
    if let Ok(out) = std::env::var(batten::lap_corpus::OUT_ENV) {
        std::fs::write(out, lines.join("\n") + "\n").expect("write the fixture lines");
    }
}

/// Fails by: a `real` case with no scenario passing the cases-file check
/// (CLOUD-3123).
#[test]
fn every_real_case_has_a_scenario() {
    let all = cases();
    let unscenarioed: Vec<&str> = all
        .case
        .iter()
        .filter(|case| case.real && case.scenario.is_none())
        .map(|case| case.id.as_str())
        .collect();
    assert_eq!(
        unscenarioed,
        Vec::<&str>::new(),
        "real cases with no scenario"
    );
    let killed: BTreeSet<&str> = all
        .case
        .iter()
        .filter(|case| case.killed)
        .map(|case| case.id.as_str())
        .collect();
    assert_eq!(killed, ["A6", "A6b"].into(), "the killed laps, both real");
    let typed = |scenario: Option<&str>| Case {
        real: true,
        scenario: scenario.map(str::to_owned),
        ..owed("x", "`ran=0`")
    };
    let mut unowed = typed(None);
    unowed.owed_by = None;
    unowed.owed_for = None;
    let lap = measured(&[("ran", "0"), (LAP_SCENARIO, "b")]);
    assert!(
        judge(&unowed, &lap).is_err(),
        "a real case with no scenario fails"
    );
}

/// Fails by: a real case typed with one scenario whose lap printed another
/// passing (CLOUD-3123), or a matching one failing.
#[test]
fn a_typed_scenario_that_differs_from_the_measured_one_fails() {
    let typed = |scenario: &str| {
        let mut case = owed("x", "`ran=0`");
        case.real = true;
        case.scenario = Some(scenario.to_owned());
        case.owed_by = None;
        case.owed_for = None;
        case
    };
    let lap = measured(&[("ran", "0"), (LAP_SCENARIO, "c")]);
    assert!(
        judge(&typed("c"), &lap).is_ok(),
        "the measured scenario holds"
    );
    assert!(
        judge(&typed("b"), &lap).is_err(),
        "a scenario typed by hand that the lap contradicts fails"
    );
    let unprinted = measured(&[("ran", "0")]);
    assert!(
        judge(&typed("c"), &unprinted).is_err(),
        "an unprinted scenario fails"
    );
}

fn owed(owed_for: &str, expect: &str) -> Case {
    Case {
        id: String::from("Z1"),
        section: String::from("test"),
        real: false,
        scenario: None,
        killed: false,
        kinds: Vec::new(),
        given: String::from("a case"),
        expect: expect.to_owned(),
        owed_by: Some(String::from("CLOUD-1")),
        owed_for: Some(owed_for.to_owned()),
    }
}

fn measured(pairs: &[(&str, &str)]) -> Outcome {
    Outcome {
        counters: pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        broken: BTreeSet::new(),
    }
}

/// Fails by: an owed case that measured everything it asserts judged `Ok`,
/// which would let a case earned in the tree keep its owed mark forever.
#[test]
fn an_owed_case_that_passes_is_red() {
    let case = owed("minted", "`ran=0 minted=0`");
    assert!(judge(&case, &measured(&[("ran", "0"), ("minted", "0")])).is_err());
    assert!(judge(&case, &measured(&[("ran", "0")])).is_ok());
}

/// Fails by: a case that asserts `pushed` and ran with no store (so no
/// `pushed` was read) judged `Ok` by an owed line for `pushed`: nothing it
/// claims about the store was measured, so it is an unbuilt scenario.
#[test]
fn a_case_asserting_pushed_with_no_store_is_unbuilt() {
    let case = owed("pushed", "`ran=0 pushed=0`");
    let unwired = measured(&[("ran", "0")]);
    assert!(failures(&case, &unwired).contains("scenario"));
    assert!(judge(&case, &unwired).is_err());
    assert!(
        !failures(&case, &measured(&[("ran", "0"), ("pushed", "0")])).contains("scenario"),
        "a measured `pushed` is a scenario built"
    );
}

/// Fails by: an owed case judged `Ok` while a counter other than the one it
/// is owed for went unmeasured, or a behaviour it checks was found broken.
#[test]
fn an_owed_case_that_fails_for_another_reason_is_red() {
    let case = owed("minted", "`ran=0 minted=0`");
    assert!(
        judge(&case, &Outcome::default()).is_err(),
        "`ran` unmeasured too"
    );
    let mut outcome = measured(&[("ran", "0")]);
    outcome.broken.insert(String::from("I1"));
    assert!(judge(&case, &outcome).is_err(), "I1 broken too");
    let case = owed("keys", "`ran=0`");
    assert!(
        judge(&case, &measured(&[("ran", "0")])).is_err(),
        "owed for a counter that did not fail"
    );
}

/// `ran` is the ledger's count, not the engine's: a cold lap appends one line
/// per unit, a second lap at the same head appends none, and an edit to one
/// unit's file appends exactly that unit.
///
/// Fails by: `ran` read from anything but the ledger, or a ledger a unit does
/// not append to when it executes.
#[test]
fn ran_is_read_from_the_units_ledger() {
    let (dir, ledger) = fixture("ledger");
    let cold = lap(&dir, "ledger");
    assert_eq!(
        cold.status.code(),
        Some(0),
        "{}{}",
        stdout(&cold),
        stderr(&cold)
    );
    let mut cold_ran = ran(&ledger, 0);
    cold_ran.sort();
    assert_eq!(cold_ran, ["f-a", "f-b"], "a cold lap runs every unit once");
    let again = lap(&dir, "ledger");
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(
        ran(&ledger, 2),
        Vec::<String>::new(),
        "the same head runs nothing"
    );
    common::write(&dir, "a.txt", "edited\n");
    common::git_in(&dir, &["commit", "-qam", "edit a"]);
    let edit = lap(&dir, "ledger");
    assert_eq!(edit.status.code(), Some(0));
    assert_eq!(ran(&ledger, 2), ["f-a"]);
    assert!(
        !engine_counters(&edit).contains_key("ran"),
        "`ran` is never the engine's to report"
    );
}

/// A process the lap started that left its process group is still counted,
/// by the marker in its environment, until it exits.
///
/// Fails by: counting by process group, which a detached child leaves.
#[test]
#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: the case needs a raw child it can move out of its process group, which no common helper spawns"
)]
fn a_process_that_left_the_group_is_counted() {
    // OFF LINUX THERE IS NOTHING TO COUNT IN: `procs_left` reads procfs, so
    // the case observes nothing there and asserts nothing.
    if !cfg!(target_os = "linux") {
        return;
    }
    let root = common::scratch("receipt-conformance-procs");
    let fifo = root.join("hold");
    common::fifo(&fifo);
    let case = format!("procs-{}", std::process::id());
    assert_eq!(procs_left(&case), 0);
    let mut cat = std::process::Command::new("cat");
    cat.arg(&fifo)
        .stdout(std::process::Stdio::null())
        .env(MARK, &case);
    let mut child = detached(&mut cat).spawn().expect("start a detached child");
    // COUNTED ONLY ONCE IT HAS EXEC'D: between fork and exec the child's
    // `environ` is still this process's, without the marker, and a count
    // taken there read 0 under a loaded parallel run. Opening the fifo to
    // write blocks until `cat` opens it to read, which it does only after
    // exec, so the count below sees the exec'd environment, with no clock.
    let mut release = std::fs::OpenOptions::new()
        .write(true)
        .open(&fifo)
        .expect("the child opened the fifo");
    let counted = procs_left(&case);
    std::io::Write::write_all(&mut release, b"go\n").expect("release the child");
    drop(release);
    child.wait().expect("reap the child");
    assert_eq!(counted, 1, "the detached child is counted");
    assert_eq!(procs_left(&case), 0, "an exited child is not");
}

/// I1: a unit the lap answered from a receipt is re-executed from the fixture
/// and its verdict compared with the lap's; a unit whose file is gone would
/// re-execute red, and a lap that called it green disagrees.
///
/// Fails by: a soundness check that asks the engine, or compares nothing.
#[test]
fn a_skipped_unit_is_re_executed_and_its_verdict_compared() {
    let (dir, _ledger) = fixture("sound");
    assert_eq!(lap(&dir, "sound").status.code(), Some(0));
    let again = lap(&dir, "sound");
    assert_eq!(again.status.code(), Some(0));
    let verdicts = stage_verdicts(&again);
    let not_run: Vec<&Unit> = UNITS
        .iter()
        .filter(|unit| {
            verdicts
                .get(unit.step)
                .is_some_and(|verdict| verdict == "hit")
        })
        .collect();
    assert_eq!(
        not_run.len(),
        UNITS.len(),
        "both units answered: {verdicts:?}"
    );
    assert_eq!(sound(&dir, true, &not_run), Ok(()));
    std::fs::remove_file(dir.join("a.txt")).expect("remove a unit's file");
    assert_eq!(
        sound(&dir, true, &not_run),
        Err(vec![String::from("f-a re-executes false, lap said true")])
    );
}

/// `refspec` pushed from `dir` to the pool's loopback origin, as a branch's
/// commits reach its remote before another container reads its receipts.
fn pushed(pool: &Pool, dir: &Path, refspec: &str) {
    let out = git_over(&pool.host, dir, &["push", "-q", "origin", refspec]);
    assert!(out.status.success(), "{}", stderr(&out));
}

/// `git` against the loopback host, trusting its CA, never prompting.
#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: a git client that must reach the loopback store with the proxy and CA variables cleared, which `common::git_in` keeps"
)]
fn git_over(
    host: &crate::common::state_host::Host,
    dir: &Path,
    args: &[&str],
) -> std::process::Output {
    std::process::Command::new("git")
        .arg("-c")
        .arg(format!("http.sslCAInfo={}", host.ca.display()))
        .args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=2"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // THE HOST'S CA, NOT THE CONTAINER'S: `GIT_SSL_CAINFO` outranks
        // `http.sslCAInfo`, and a proxy never reaches loopback.
        .env_remove("GIT_SSL_CAINFO")
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .env_remove("HTTP_PROXY")
        .env_remove("http_proxy")
        .current_dir(dir)
        .streamed_output()
        .expect("run git against the host")
}

/// THE LOOPBACK STORE'S OWN BEHAVIOUR, one case each (CLOUD-2904): how
/// `state_host` handles one request under each fault a case can queue, and
/// what it counts. Driven through [`state_host::handle`] with a stub answer, so
/// no TLS, no git and no clock; the wire half is every other case here that
/// pushes through the host. Each fails by the fault answering plainly, or by
/// a request or its bytes going uncounted, which lets a case's `rpc` or fault
/// row pass unmeasured.
///
/// [`state_host::handle`]: crate::common::state_host::handle
mod loopback {
    use crate::common::state_host::{Fault, Handled, Reply, Traffic, handle, take_fault};

    const PACK: &str = "/owner/state/git-receive-pack";

    /// `handle` over a four-byte body, the stub's answer `ok`, and what body
    /// the stub was handed (`None`: never called).
    fn handled(fault: Option<Fault>) -> (Handled, Option<Vec<u8>>) {
        let mut seen = None;
        let handled = handle(PACK, b"pack".to_vec(), fault, |body| {
            seen = Some(body.to_vec());
            Some(b"ok".to_vec())
        });
        (handled, seen)
    }

    #[test]
    fn a_plain_request_is_applied_and_answered_with_the_smart_type() {
        let (handled, seen) = handled(None);
        assert!(handled.applied);
        assert_eq!(seen.as_deref(), Some(&b"pack"[..]));
        let Reply::Head(head, body) = handled.reply else {
            panic!("answered: {:?}", handled.reply);
        };
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
        assert!(
            head.contains("Content-Type: application/x-git-receive-pack-result\r\n"),
            "{head}"
        );
        assert_eq!(body.as_deref(), Some(&b"ok"[..]));
    }

    #[test]
    fn a_request_no_repository_answers_is_a_404() {
        let handled = handle(PACK, b"pack".to_vec(), None, |_| None);
        assert!(
            matches!(handled.reply, Reply::Head(ref head, None) if head.starts_with("HTTP/1.1 404"))
        );
    }

    #[test]
    fn every_request_is_counted_with_the_bytes_read_and_written() {
        let mut traffic = Traffic::default();
        traffic.record(&handled(None).0);
        traffic.record(&handled(Some(Fault::NeverAnswer)).0);
        assert_eq!(
            traffic,
            Traffic {
                rpc: 2,
                bytes_read: 8,
                bytes_written: 2,
            },
            "two requests of four bytes each, one answered with two"
        );
    }

    #[test]
    fn a_refused_request_applies_nothing_and_answers_its_status() {
        for (fault, status) in [
            (Fault::Fail, "500"),
            (Fault::RateLimited, "429"),
            (Fault::Expired, "401"),
        ] {
            let (handled, seen) = handled(Some(fault));
            assert!(!handled.applied, "{fault:?}");
            assert_eq!(seen, None, "{fault:?} never reaches the repository");
            assert!(
                matches!(handled.reply, Reply::Head(ref head, None) if head.starts_with(&format!("HTTP/1.1 {status} "))),
                "{fault:?}: {:?}",
                handled.reply
            );
        }
    }

    #[test]
    fn a_push_applied_in_part_hands_the_repository_half_its_body() {
        let (handled, seen) = handled(Some(Fault::ApplyInPart));
        assert!(handled.applied);
        assert_eq!(seen.as_deref(), Some(&b"pa"[..]));
        assert_eq!(handled.read, 4, "the whole body was read");
    }

    #[test]
    fn a_dropped_reply_still_applies_the_request() {
        let (handled, seen) = handled(Some(Fault::ApplyDropReply));
        assert!(handled.applied);
        assert!(seen.is_some());
        assert_eq!(handled.reply, Reply::Drop);
    }

    #[test]
    fn an_applied_request_never_answered_is_held_open() {
        let (handled, seen) = handled(Some(Fault::ApplyNeverAnswer));
        assert!(handled.applied && seen.is_some());
        assert_eq!(handled.reply, Reply::Hold);
    }

    #[test]
    fn a_request_never_answered_is_held_and_applies_nothing() {
        let (handled, seen) = handled(Some(Fault::NeverAnswer));
        assert!(!handled.applied);
        assert_eq!(seen, None);
        assert_eq!(handled.reply, Reply::Hold);
    }

    #[test]
    fn a_reset_applies_nothing_and_drops_the_connection() {
        let (handled, seen) = handled(Some(Fault::Reset));
        assert!(!handled.applied);
        assert_eq!(seen, None);
        assert_eq!(handled.reply, Reply::Drop);
    }

    /// THE POST ALONE: `info/refs?service=git-receive-pack` ends with the
    /// service's name too, so a fault queued on the POST must not land on the
    /// advertisement before it. And faults are taken in order, one per request.
    #[test]
    fn a_queued_fault_lands_on_the_next_request_it_names_in_order() {
        let mut queued = vec![
            ("/git-receive-pack", Fault::Fail),
            ("/git-receive-pack", Fault::Reset),
        ];
        assert_eq!(
            take_fault(
                &mut queued,
                "/owner/state/info/refs?service=git-receive-pack"
            ),
            None,
            "the advertisement is not the POST"
        );
        assert_eq!(take_fault(&mut queued, PACK), Some(Fault::Fail));
        assert_eq!(take_fault(&mut queued, PACK), Some(Fault::Reset));
        assert_eq!(
            take_fault(&mut queued, PACK),
            None,
            "each fault is taken once"
        );
    }
}

/// A directory holding a `rustc` shim that appends one line to `ledger` per
/// invocation, then runs the next `rustc` on `PATH` after its own directory:
/// put first on a fixture's `PATH`, it is the conformance suite's `compiles`.
/// The shim is Rust, compiled here by the toolchain's own `rustc`: no shell.
fn rustc_shim(root: &Path, ledger: &Path) -> PathBuf {
    let dir = root.join("shim");
    std::fs::create_dir_all(&dir).expect("make the shim's directory");
    compiled(root, "rustc", &shim_source(ledger));
    dir
}

/// `source` compiled by the toolchain's `rustc` to `<root>/shim/<name>`, the
/// executable's path returned: a fixture program with no shell in it.
fn compiled(root: &Path, name: &str, source: &str) -> PathBuf {
    let dir = root.join("shim");
    std::fs::create_dir_all(&dir).expect("make the program's directory");
    let file = root.join(format!("{name}.rs"));
    std::fs::write(&file, source).expect("write the program");
    let exe = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    #[expect(
        clippy::disallowed_types,
        reason = "stays, and test-only: compiling a fixture program is a raw rustc call, which no common helper makes"
    )]
    let built = std::process::Command::new("rustc")
        .args(["--edition", "2024", "-o"])
        .arg(&exe)
        .arg(&file)
        .streamed_output()
        .expect("compile the fixture program");
    assert!(built.status.success(), "{}", stderr(&built));
    exe
}

/// A judging tool whose `--version` prints `version`'s contents, so a case
/// moves the tool's version by rewriting one file.
fn version_tool(root: &Path, version: &Path) -> PathBuf {
    // A Rust string literal of the path: `String`'s `Debug` quotes and escapes.
    let version = version.display().to_string();
    compiled(
        root,
        "judge",
        &format!(
            "fn main() {{\n    print!(\"{{}}\", std::fs::read_to_string({version:?}).expect(\"the version\"));\n}}\n"
        ),
    )
}

/// The shim's source: append to `ledger`, drop its own directory from `PATH`,
/// and hand every argument to the next `rustc`, exiting with its code.
fn shim_source(ledger: &Path) -> String {
    // A Rust string literal of the path: `String`'s `Debug` quotes and escapes.
    let ledger = ledger.display().to_string();
    format!(
        r#"use std::io::Write as _;
fn main() {{
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open({ledger:?})
        .and_then(|mut file| file.write_all(b"rustc\n"))
        .expect("append to the ledger");
    let own = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().and_then(|dir| dir.canonicalize().ok()));
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let rest: Vec<_> = std::env::split_paths(&inherited)
        .filter(|dir| dir.canonicalize().ok() != own)
        .collect();
    let status = std::process::Command::new("rustc")
        .args(std::env::args_os().skip(1))
        .env("PATH", std::env::join_paths(rest).expect("join PATH"))
        .status()
        .expect("run the next rustc");
    std::process::exit(status.code().unwrap_or(1));
}}
"#
    )
}

/// `compiles` is the shim's ledger: each `rustc` invocation through it adds
/// one line, and the real compiler still answers.
///
/// Fails by: a shim that does not append, or one that recurses into itself.
#[test]
#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: the case runs the rustc shim directly, as cargo would, to read the ledger it writes"
)]
fn compiles_is_read_from_the_shim_ledger() {
    let root = common::scratch("receipt-conformance-shim");
    let ledger = root.join("compiles");
    let shim = rustc_shim(&root, &ledger);
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(shim).chain(std::env::split_paths(&inherited)))
        .expect("join PATH");
    for _ in 0..2 {
        let out = std::process::Command::new("rustc")
            .arg("--version")
            .env("PATH", &path)
            .streamed_output()
            .expect("run rustc through the shim");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("rustc "));
    }
    assert_eq!(ran(&ledger, 0).len(), 2, "two invocations, two lines");
}

/// A lap of `dir` started, not awaited, holding `unit` at its start: the unit
/// writes its pid to `report` and blocks reading `go`.
fn lap_held(
    dir: &Path,
    case: &str,
    held: (&str, bool),
    fifos: (&Path, &Path),
    record: Option<&Path>,
    wired: Option<(&crate::common::state_host::Host, &Path)>,
    envs: &[(&str, &str)],
) -> std::process::Child {
    lap_held_command(dir, case, held, fifos, record, wired, envs)
        .spawn()
        .expect("start the lap")
}

/// [`lap_held`]'s command, not yet spawned, so a case can replace a stream.
fn lap_held_command(
    dir: &Path,
    case: &str,
    (unit, after): (&str, bool),
    (report, go): (&Path, &Path),
    record: Option<&Path>,
    wired: Option<(&crate::common::state_host::Host, &Path)>,
    envs: &[(&str, &str)],
) -> common::Batten {
    use crate::common::StateHome as _;
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&inherited)))
        .expect("join PATH");
    let mut command = common::batten();
    command
        .args(["land", "verify"])
        .envs(envs.iter().copied())
        .env("PATH", path)
        .env(MARK, case)
        .env(
            if after {
                "CONFORMANCE_HOLD_AFTER"
            } else {
                "CONFORMANCE_HOLD"
            },
            unit,
        )
        .env("CONFORMANCE_REPORT", report)
        .env("CONFORMANCE_GO", go)
        .env(
            "LAND_VERIFY",
            format!("{} step graph run lap", common::batten_exe()),
        )
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("MISE_TASK_PGID_MANAGED")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(record.map_or_else(std::process::Stdio::null, |path| {
            std::fs::File::create(path)
                .expect("create the lap record")
                .into()
        }));
    if let Some((host, state)) = wired {
        command
            .env(
                batten::session::STATE_REPO_ENV,
                crate::receipt_publish::STATE_PATH,
            )
            .env("SSL_CERT_FILE", &host.ca)
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .state_dir(state);
    }
    command
}

/// K6, held at a unit: a lap killed while one unit blocks at its start, before
/// it ran, leaves that unit out of the ledger, and the same command again runs
/// it and only the units not yet run; no process of the killed lap survives.
///
/// Fails by: a hold that never blocks (the unit is in the ledger before the
/// kill), or a re-run that repeats a unit the killed lap finished.
#[test]
fn a_lap_stopped_at_a_unit_runs_that_unit_again_and_nothing_finished() {
    // OFF LINUX THERE IS NOTHING TO OBSERVE: `procs_left` reads procfs and the
    // held unit is awaited through a pidfd, so the case asserts nothing there.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, ledger) = fixture("held-unit");
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("held-unit-{}", std::process::id());
    let mut child = lap_held(&dir, &case, ("f-b", false), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let before: Vec<String> = ran(&ledger, 0);
    assert_eq!(before, ["f-a"], "f-a finished, f-b held before it ran");
    let pidfd = watch(&pid);
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    let again = lap(&dir, &case);
    assert_eq!(
        again.status.code(),
        Some(0),
        "{}{}",
        stdout(&again),
        stderr(&again)
    );
    await_gone(&pidfd);
    assert_eq!(procs_left(&case), 0, "no process of either lap survives");
    let rerun = ran(&ledger, before.len());
    assert!(
        rerun.contains(&String::from("f-b")),
        "the held unit runs again: {rerun:?}"
    );
    // A FINISHED UNIT IS NOT RUN AGAIN at K6: `f-a` ran before `f-b` started,
    // so it recorded before the hold. One stop point on one fixture; X1 is
    // earned across every point, scenario and kind, never by this alone.
    assert_eq!(
        rerun,
        ["f-b"],
        "only the held unit runs again, after {before:?}"
    );
}

/// K7, held after a unit: a lap killed once `f-b` finished its work and before
/// its pass recorded runs `f-b` again (it was in flight, I5) and never `f-a`,
/// which recorded before `f-b` started.
///
/// Fails by: an after-hold that never blocks (the lap exits before the kill),
/// or a re-run that repeats the unit finished before the held one.
#[test]
fn a_lap_stopped_after_a_unit_finished_runs_only_that_unit_again() {
    // OFF LINUX THERE IS NOTHING TO OBSERVE: `procs_left` reads procfs and the
    // held unit is awaited through a pidfd, so the case asserts nothing there.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, ledger) = fixture("held-after");
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("held-after-{}", std::process::id());
    let mut child = lap_held(&dir, &case, ("f-b", true), (&report, &go), None, None, &[]);
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let before = ran(&ledger, 0);
    assert_eq!(before, ["f-a", "f-b"], "both ran, f-b held after its work");
    let pidfd = watch(&pid);
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    let again = lap(&dir, &case);
    assert_eq!(
        again.status.code(),
        Some(0),
        "{}{}",
        stdout(&again),
        stderr(&again)
    );
    await_gone(&pidfd);
    assert_eq!(procs_left(&case), 0, "no process of either lap survives");
    assert_eq!(
        ran(&ledger, before.len()),
        ["f-b"],
        "the in-flight unit alone"
    );
}

/// X1's unwired slice: every engine stop point, SIGKILL, re-invoked in the same
/// container. Each cell is its own fixture, held at its point through the
/// engine's stop seam, killed (holder and lap), and laps again: the second lap
/// exits 0, leaves no process behind, and runs no unit more than once past its
/// stopped run. A point the unwired lap never reaches is reported, not earned.
///
/// Fails by: a recovery lap that fails or repeats a finished unit twice over,
/// a process surviving the kill, or a hold that blocks a lap it should not.
#[test]
fn every_engine_stop_point_killed_recovers_in_the_same_container() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let cells: Vec<(&str, Option<Vec<String>>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = batten_facts::stop::POINTS
            .iter()
            .map(|&(point, _)| scope.spawn(move || (point, x1_cell(point))))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("a cell's thread"))
            .collect()
    });
    let reached: Vec<&str> = cells
        .iter()
        .filter_map(|(point, rerun)| rerun.as_ref().map(|_| *point))
        .collect();
    // A SEAM THAT NEVER FIRES MEASURED NOTHING: K3 is a store write every
    // cold lap makes, so an unwired lap that reaches no point is a broken
    // seam, not a recovered one. THE MATRIX RUNS IN SECONDS (dispatcher,
    // 5 Dec) BY ITS SHAPE, not by a clock assertion (`wall_clock`): one cell
    // is one fixture and two laps, every cell on its own thread above.
    assert!(
        reached.contains(&"K3"),
        "the seam fired nowhere: {reached:?}"
    );
}

/// One lap of `dir` with the engine's stop seam set by `seam` (pairs added to
/// STOP/REPORT/GO): `true` when a process reached the point and the whole run
/// was killed there, `false` when the lap exited first (asserted green).
fn held_run(dir: &Path, case: &str, label: &str, seam: &[(&str, &str)]) -> bool {
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (
        root.join(format!("report-{label}")),
        root.join(format!("go-{label}")),
    );
    common::fifo(&report);
    common::fifo(&go);
    let (unit_report, unit_go) = (root.join("unit-report"), root.join("unit-go"));
    let (report_s, go_s) = (
        report.to_str().expect("utf-8").to_owned(),
        go.to_str().expect("utf-8").to_owned(),
    );
    let mut envs = vec![
        (batten_facts::stop::REPORT, report_s.as_str()),
        (batten_facts::stop::GO, go_s.as_str()),
    ];
    envs.extend_from_slice(seam);
    let mut child = lap_held(
        dir,
        case,
        ("no-such-unit", false),
        (&unit_report, &unit_go),
        None,
        None,
        &envs,
    );
    // A POINT NEVER REACHED must not hang the reader: once the lap exits, a
    // writer opens and closes the fifo, and the empty read says so.
    let closer = {
        let report = report.clone();
        std::thread::spawn(move || {
            let status = child.wait().expect("reap the lap");
            drop(std::fs::OpenOptions::new().write(true).open(&report));
            status
        })
    };
    let pid = std::fs::read_to_string(&report).expect("read the report fifo");
    if pid.trim().is_empty() {
        let status = closer.join().expect("the closer");
        assert!(status.success(), "{label}: an unheld lap is green");
        return false;
    }
    let held = watch(&pid);
    kill_marked(case);
    // THE CLOSER'S WRITE-OPEN NEEDS A READER: the pid is already read, so a
    // second read is its partner, ending when the closer closes.
    let _ = std::fs::read_to_string(&report);
    let _ = closer.join().expect("the closer");
    await_gone(&held);
    true
}

/// The store writes one uninterrupted lap of `dir` makes, counted by `N1`.
fn writes_of(dir: &Path, case: &str, label: &str) -> u64 {
    let count = dir
        .parent()
        .expect("the fixture's root")
        .join(format!("count-{label}"));
    let count_s = count.to_str().expect("utf-8").to_owned();
    let reached = held_run(
        dir,
        case,
        label,
        &[
            (batten_facts::stop::STOP, "N1"),
            (batten_facts::stop::COUNT, &count_s),
            (batten_facts::stop::NTH, "0"),
        ],
    );
    assert!(!reached, "{label}: n=0 never holds");
    std::fs::metadata(&count).map_or(0, |meta| meta.len())
}

// X14: every run stopped after exactly `n` store writes, for each `n` above
// the `s` a start-up takes, completes within ceil(work / (n - s)) + 1 runs,
// `work` the writes of an uninterrupted cold lap.
fn case_x14(case: &Case) -> Outcome {
    if !cfg!(target_os = "linux") {
        return measured(&[]);
    }
    let (probe, _) = fixture(&own(case, "-probe"));
    let tag = format!("x14-{}", std::process::id());
    let work = writes_of(&probe, &tag, "cold");
    let start = writes_of(&probe, &tag, "warm");
    let mut outcome = measured(&[("work", &work.to_string()), ("s", &start.to_string())]);
    if work <= start {
        outcome.broken.insert(String::from("scenario"));
        return outcome;
    }
    // EACH `n` AT ONCE (#1276), as `operations_fail` runs its remote kinds:
    // every `n` sweeps a fixture of its own under labels of its own, so no
    // sweep reads another's, and each holds its own bound.
    let sweeps: Vec<(u64, u64, u64)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (start + 1..=start + 4)
            .map(|n| {
                // ITS OWN MARK: `held_run` kills what the tag marks, so a
                // shared one let one sweep's kill take another's laps.
                let tag = format!("{tag}-n{n}");
                scope.spawn(move || {
                    let (dir, _) = fixture(&own(case, &format!("-n{n}")));
                    let bound = work.div_ceil(n - start) + 1;
                    let mut runs = 0;
                    loop {
                        runs += 1;
                        let count = dir.parent().expect("root").join(format!("count-{runs}"));
                        let count_s = count.to_str().expect("utf-8").to_owned();
                        // HELD AT THE NEXT WRITE, uncommitted: `n` writes are durable, the
                        // run stopped after exactly `n` (N1 holds before its commit).
                        let nth = (n + 1).to_string();
                        let stopped = held_run(
                            &dir,
                            &tag,
                            &format!("n{n}-{runs}"),
                            &[
                                (batten_facts::stop::STOP, "N1"),
                                (batten_facts::stop::COUNT, &count_s),
                                (batten_facts::stop::NTH, &nth),
                            ],
                        );
                        if !stopped || runs > bound {
                            break;
                        }
                    }
                    (n, runs, bound)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("an n sweep"))
            .collect()
    });
    for (n, runs, bound) in sweeps {
        outcome
            .counters
            .insert(format!("runs_n{n}"), runs.to_string());
        if runs > bound {
            outcome.broken.insert(String::from("behaviour"));
        }
    }
    outcome
}

/// One X1 cell at `point`: `None` when the unwired lap never reaches it, else
/// the units the recovery lap ran.
fn x1_cell(point: &str) -> Option<Vec<String>> {
    let (dir, ledger) = fixture(&format!("x1-{point}"));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (unit_report, unit_go) = (root.join("unit-report"), root.join("unit-go"));
    let case = format!("x1-{point}-{}", std::process::id());
    let (report_s, go_s) = (
        report.to_str().expect("utf-8").to_owned(),
        go.to_str().expect("utf-8").to_owned(),
    );
    let mut child = lap_held(
        &dir,
        &case,
        ("no-such-unit", false),
        (&unit_report, &unit_go),
        None,
        None,
        &[
            (batten_facts::stop::STOP, point),
            (batten_facts::stop::REPORT, &report_s),
            (batten_facts::stop::GO, &go_s),
        ],
    );
    // A POINT NEVER REACHED must not hang the reader: once the lap exits, a
    // writer opens and closes the fifo, and the empty read says so.
    let closer = {
        let report = report.clone();
        std::thread::spawn(move || {
            let status = child.wait().expect("reap the lap");
            drop(std::fs::OpenOptions::new().write(true).open(&report));
            status
        })
    };
    let pid = std::fs::read_to_string(&report).expect("read the report fifo");
    if pid.trim().is_empty() {
        let status = closer.join().expect("the closer");
        assert!(status.success(), "{point}: an unheld lap is green");
        return None;
    }
    let before = ran(&ledger, 0);
    let held = watch(&pid);
    kill_marked(&case);
    // THE CLOSER'S WRITE-OPEN NEEDS A READER: the pid is already read, so a
    // second read is its partner, ending when the closer closes.
    let _ = std::fs::read_to_string(&report);
    let _ = closer.join().expect("the closer");
    await_gone(&held);
    let again = lap(&dir, &case);
    assert_eq!(
        again.status.code(),
        Some(0),
        "{point}: {}{}",
        stdout(&again),
        stderr(&again)
    );
    assert_eq!(procs_left(&case), 0, "{point}: no process survives");
    let rerun = ran(&ledger, before.len());
    for unit in &rerun {
        assert!(
            before.iter().filter(|done| *done == unit).count() <= 1,
            "{point}: {unit} ran again after it had already run: {before:?} then {rerun:?}"
        );
    }
    Some(rerun)
}

/// One X1 cell at `point` in a WIRED container (a state host and its origin):
/// `None` when the lap never reaches the point, else the units the recovery
/// lap ran. The unwired [`x1_cell`] cannot reach the store's publish points
/// (K9, K15), so X1 over the unwired matrix alone covered half its points.
fn x1_wired_cell(point: &str) -> Option<Vec<String>> {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    use batten_facts::stop::{GO, REPORT, STOP};
    let name = format!("x1w-{point}");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name(format!("ledger-{name}"));
    units_into(&one, &ledger);
    let state = common::scratch(&format!("{name}-state")).join("state");
    let root = one.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (
        root.join(format!("report-{name}")),
        root.join(format!("go-{name}")),
    );
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("{name}-{}", std::process::id());
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, point),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    let held = lap_held(
        &one,
        &case,
        ("", false),
        (&report, &go),
        None,
        Some((&host, &state)),
        &envs,
    );
    if kill_at_stop(held, &report).is_err() {
        return None;
    }
    kill_marked(&case);
    let before = ran(&ledger, 0);
    let again = lap_wired(&one, &case, (&host, &state), &["land", "verify"]);
    assert_eq!(
        again.status.code(),
        Some(0),
        "{point} wired: {}{}",
        stdout(&again),
        stderr(&again)
    );
    assert_eq!(procs_left(&case), 0, "{point} wired: no process survives");
    let rerun = ran(&ledger, before.len());
    for unit in &rerun {
        assert!(
            before.iter().filter(|done| *done == unit).count() <= 1,
            "{point} wired: {unit} ran again after it had already run: {before:?} then {rerun:?}"
        );
    }
    Some(rerun)
}

/// X1: every engine stop point, killed there and re-invoked in the same
/// container, unwired and wired, each cell its own fixture and in parallel.
/// A cell asserts the recovery is green, leaves no process, and runs no unit
/// that had already run; a point no lap reaches measures nothing, so the case
/// fails unless both K3 cells (a store write every cold lap makes) fired.
fn case_x1(_case: &Case) -> Outcome {
    if !cfg!(target_os = "linux") {
        return measured(&[]);
    }
    let cells: Vec<(String, bool)> = std::thread::scope(|scope| {
        let handles: Vec<_> = batten_facts::stop::POINTS
            .iter()
            .flat_map(|&(point, _)| [(point, false), (point, true)])
            .map(|(point, wired)| {
                scope.spawn(move || {
                    let reached = if wired {
                        x1_wired_cell(point)
                    } else {
                        x1_cell(point)
                    };
                    (
                        format!("{point}{}", if wired { "w" } else { "" }),
                        reached.is_some(),
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("an X1 cell held its invariants"))
            .collect()
    });
    let reached: Vec<&str> = cells
        .iter()
        .filter(|(_, reached)| *reached)
        .map(|(cell, _)| cell.as_str())
        .collect();
    let mut outcome = measured(&[("reached", &reached.len().to_string())]);
    if !reached.contains(&"K3") || !reached.contains(&"K3w") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// One X2 cell at `point`: a wired lap killed there, its container DESTROYED
/// (checkout and state removed), then a fresh container pulls and laps.
/// `None` when the lap never reaches the point. Asserts the recovery is green
/// and leaves no process, and that a second fresh container afterwards runs
/// nothing: every receipt the recovery needed reached the store.
fn x2_cell(point: &str) -> Option<usize> {
    use batten_facts::stop::{GO, REPORT, STOP};
    let pool = Pool::new(&format!("x2-{}", point.to_lowercase()));
    let (dir, state) = pool.container();
    let root = common::scratch(&format!("scenario-x2-{point}-fifos"));
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let case = format!("x2-{point}-{}", std::process::id());
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, point),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    let held = lap_held(
        &dir,
        &case,
        ("", false),
        (&report, &go),
        None,
        Some((&pool.host, &state)),
        &envs,
    );
    if kill_at_stop(held, &report).is_err() {
        return None;
    }
    kill_marked(&case);
    // THE OLD CONTAINER IS GONE: nothing it held locally survives.
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&state);
    let lap_fresh = |label: &str| {
        let (fresh, fresh_state) = pool.container();
        let pulled = lap_wired(
            &fresh,
            &case,
            (&pool.host, &fresh_state),
            &["receipt", "pull"],
        );
        assert!(
            pulled.status.success(),
            "{point} {label} pull: {}",
            stderr(&pulled)
        );
        let from = ran(&pool.ledger, 0).len();
        let out = lap_wired(
            &fresh,
            &case,
            (&pool.host, &fresh_state),
            &["land", "verify"],
        );
        assert_eq!(
            out.status.code(),
            Some(0),
            "{point} {label}: {}{}",
            stdout(&out),
            stderr(&out)
        );
        ran(&pool.ledger, from)
    };
    let recovered = lap_fresh("recovery");
    assert_eq!(procs_left(&case), 0, "{point}: no process survives");
    let after = lap_fresh("after");
    assert!(
        after.is_empty(),
        "{point}: a fresh container after the recovery ran {after:?}"
    );
    Some(recovered.len())
}

/// X4: one wired container at concurrency 1, every run stopped after exactly
/// one more receipt is pushed (U1, counted from a fresh file per run), until a
/// run completes. It must complete within `|need|` + 1 runs, and no unit runs
/// twice: each unit's receipt was pushed before the stop that followed it.
fn case_x4(case: &Case) -> Outcome {
    use batten_facts::stop::{COUNT, GO, NTH, REPORT, STOP};
    if !cfg!(target_os = "linux") {
        return measured(&[]);
    }
    let pool = Pool::new(&case.id.to_lowercase());
    let (dir, state) = pool.container();
    let tag = format!("x4-{}", std::process::id());
    let need = UNITS.len();
    let mut runs = 0;
    // PER LAP, NEVER OVER THE WHOLE LEDGER (X4: "no unit with a PUSHED
    // receipt runs twice"). A lap stopped at U1 pushed exactly one more
    // receipt, its first unit's (concurrency 1, a fixed order), yet the graph
    // may already have started the next unit before the stop lands: that unit
    // ran with no receipt pushed, and running it again is the recovery, not a
    // repeat. Measured on #1276 under load: `ran f-a,f-b,f-b` with two pushes,
    // f-a's in lap 1 and f-b's in lap 2.
    let mut pushed: BTreeSet<String> = BTreeSet::new();
    let mut again: Vec<String> = Vec::new();
    let mut judge_lap = |from: usize, stopped: bool, pushed: &mut BTreeSet<String>| {
        let lap = ran(&pool.ledger, from);
        again.extend(lap.iter().filter(|unit| pushed.contains(*unit)).cloned());
        if stopped && let Some(first) = lap.first() {
            pushed.insert(first.clone());
        }
    };
    loop {
        runs += 1;
        let from = ran(&pool.ledger, 0).len();
        let root = common::scratch(&format!("scenario-x4-{runs}"));
        let (report, go, count) = (root.join("report"), root.join("go"), root.join("count"));
        common::fifo(&report);
        common::fifo(&go);
        let (report_s, go_s, count_s) = (
            report.to_string_lossy().into_owned(),
            go.to_string_lossy().into_owned(),
            count.to_string_lossy().into_owned(),
        );
        let held = lap_held(
            &dir,
            &tag,
            ("", false),
            (&report, &go),
            None,
            Some((&pool.host, &state)),
            &[
                (STOP, "U1"),
                (COUNT, &count_s),
                (NTH, "1"),
                (REPORT, &report_s),
                (GO, &go_s),
            ],
        );
        let stopped = kill_at_stop(held, &report).is_ok();
        if stopped {
            kill_marked(&tag);
        }
        judge_lap(from, stopped, &mut pushed);
        if !stopped || runs > need + 1 {
            break;
        }
    }
    let from = ran(&pool.ledger, 0).len();
    let after = lap_wired(&dir, &tag, (&pool.host, &state), &["land", "verify"]);
    judge_lap(from, false, &mut pushed);
    let ran_units = ran(&pool.ledger, 0);
    let mut outcome = measured(&[
        ("runs", &runs.to_string()),
        ("ran", &ran_units.join(",")),
        ("ran_after_push", &again.join(",")),
    ]);
    if runs > need + 1 || !again.is_empty() || !after.status.success() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// X2: every engine stop point, killed in a wired container that is then
/// destroyed, and recovered in a fresh one ([`x2_cell`]), all in parallel. The
/// case fails unless the K3 cell fired.
fn case_x2(_case: &Case) -> Outcome {
    if !cfg!(target_os = "linux") {
        return measured(&[]);
    }
    let cells: Vec<(&str, bool)> = std::thread::scope(|scope| {
        let handles: Vec<_> = batten_facts::stop::POINTS
            .iter()
            .map(|&(point, _)| scope.spawn(move || (point, x2_cell(point).is_some())))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("an X2 cell held its invariants"))
            .collect()
    });
    let reached: Vec<&str> = cells
        .iter()
        .filter(|(_, reached)| *reached)
        .map(|(point, _)| *point)
        .collect();
    let mut outcome = measured(&[("reached", &reached.len().to_string())]);
    if !reached.contains(&"K3") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// One X3 cell at `point`: a lap killed there, and each recovery killed there
/// again, to depth 3; then a recovery left to finish. `None` when the first
/// lap never reaches the point, else the depth the stops reached. Asserts the
/// last recovery is green and leaves no process, and that a lap after it runs
/// nothing (I1). A recovery that exits before reaching the point again ends the
/// chain there: it is that depth's recovery.
fn x3_cell(point: &str) -> Option<usize> {
    use batten_facts::stop::{GO, REPORT, STOP};
    let (dir, ledger) = fixture(&format!("x3-{point}"));
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let case = format!("x3-{point}-{}", std::process::id());
    let mut depth = 0;
    for level in 0..3 {
        let (report, go) = (
            root.join(format!("report-{level}")),
            root.join(format!("go-{level}")),
        );
        common::fifo(&report);
        common::fifo(&go);
        let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
        let envs = [
            (STOP, point),
            (REPORT, report_path.as_ref()),
            (GO, go_path.as_ref()),
        ];
        let held = lap_held(&dir, &case, ("", false), (&report, &go), None, None, &envs);
        if kill_at_stop(held, &report).is_err() {
            break;
        }
        kill_marked(&case);
        depth = level + 1;
    }
    if depth == 0 {
        return None;
    }
    let last = lap(&dir, &case);
    assert_eq!(
        last.status.code(),
        Some(0),
        "{point} after depth {depth}: {}{}",
        stdout(&last),
        stderr(&last)
    );
    assert_eq!(procs_left(&case), 0, "{point}: no process survives");
    let from = ran(&ledger, 0).len();
    let settled = lap(&dir, &case);
    assert!(settled.status.success(), "{point}: {}", stderr(&settled));
    let again = ran(&ledger, from);
    assert!(
        again.is_empty(),
        "{point}: a lap after the recovery ran {again:?}"
    );
    Some(depth)
}

/// X3: every engine stop point, its recoveries stopped at that point again to
/// depth 3 ([`x3_cell`]), all in parallel. Ruled 6 Dec (lander): "every point
/// during the recovery" is the same point at each depth; the full 14^3
/// cross-product is 2,744 fixtures and X1 already covers every point once. The
/// case fails unless the K3 chain reached depth 3.
fn case_x3(_case: &Case) -> Outcome {
    if !cfg!(target_os = "linux") {
        return measured(&[]);
    }
    let cells: Vec<(&str, Option<usize>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = batten_facts::stop::POINTS
            .iter()
            .map(|&(point, _)| scope.spawn(move || (point, x3_cell(point))))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("an X3 cell held its invariants"))
            .collect()
    });
    let reached = cells.iter().filter(|(_, depth)| depth.is_some()).count();
    let mut outcome = measured(&[("reached", &reached.to_string())]);
    let k3 = cells
        .iter()
        .find(|(point, _)| *point == "K3")
        .and_then(|(_, depth)| *depth);
    outcome
        .counters
        .insert(String::from("k3_depth"), k3.unwrap_or(0).to_string());
    if k3 != Some(3) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// K9, held at a store call: a `receipt publish` whose receive-pack the host
/// never answers is killed there, and the same command again publishes: the
/// state ref then holds the receipt, once (X12), and the stopped push left
/// no process behind.
///
/// Fails by: a fault that answers (the first publish exits on its own), or a
/// re-run that needs anything but the same command.
#[test]
fn a_publish_stopped_during_its_push_publishes_on_the_same_command_again() {
    use crate::common::StateHome as _;
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{
        ORIGIN_PATH, STATE_PATH, record as mint, state_repo, verb, wired_clone,
    };
    // OFF LINUX THERE IS NOTHING TO OBSERVE: `procs_left` reads procfs, so the
    // stopped push's leftovers cannot be counted there and the case asserts
    // nothing.
    if !cfg!(target_os = "linux") {
        return;
    }

    let case = format!("k9-{}", std::process::id());
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(&case));
    let host = https_host(
        &case,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&case, &host);
    let state = common::scratch(&format!("{case}-state")).join("state");
    mint(&one, &state, "verify");

    host.fault_on("/git-receive-pack", Fault::NeverAnswer);
    let before = host.traffic().rpc;
    let mut held = common::batten();
    held.args(["receipt", "publish"])
        .current_dir(&one)
        .env(batten::session::STATE_REPO_ENV, STATE_PATH)
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env(MARK, &case)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = held.state_dir(&state).spawn().expect("start the publish");
    // THE HOLD IS AN EVENT: the host signals the request it never answers.
    host.await_request("/git-receive-pack");
    assert!(
        child.try_wait().expect("poll the publish").is_none(),
        "held, not exited"
    );
    assert!(host.traffic().rpc > before);
    child.kill().expect("SIGKILL the publish");
    child.wait().expect("reap the publish");
    assert_eq!(procs_left(&case), 0, "the stopped push left nothing");

    let again = verb(&one, &state, &host, STATE_PATH, "publish");
    assert_eq!(again.status.code(), Some(0), "{again:?}");
    let refs = common::git_in(&state_git, &["for-each-ref", "--format=%(refname)"]);
    assert!(
        refs.lines().any(|name| name.starts_with("refs/heads/")),
        "the receipt ref: {refs}"
    );
}

/// The scenarios each stop point is applied to: the document's S0 to S6.
const SCENARIOS: [&str; 7] = [
    "S0 first run, no store",
    "S1 cold lap",
    "S2 one unit changed",
    "S3 zero-change lap",
    "S4 a shard of a pool",
    "S5 resuming an earlier stop",
    "S6 store unreachable",
];

/// Each kind of stop the document names. No signal handler writes anything,
/// so every kind is the same stop to a crash-only lap.
const STOPS: [&str; 7] = [
    "SIGKILL process group",
    "SIGKILL parent alone",
    "SIGTERM",
    "SIGINT",
    "SIGHUP",
    "SIGPIPE",
    "container destroyed",
];

/// One cell of the stop matrix: a point, a scenario, a kind of stop, and the
/// recovery rows of section X it is judged by.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Stop {
    point: String,
    scenario: &'static str,
    kind: &'static str,
}

/// The stop matrix, generated from the file's stop points: every point × every
/// scenario × every kind of stop. Never written out as rows (CLOUD-3043, 4).
fn stop_matrix(cases: &Cases) -> Vec<Stop> {
    cases
        .point
        .iter()
        .flat_map(|point| {
            SCENARIOS.iter().flat_map(move |scenario| {
                STOPS.iter().map(move |kind| Stop {
                    point: point.id.clone(),
                    scenario,
                    kind,
                })
            })
        })
        .collect()
}

/// The matrix holds every stop point the file names under every scenario and
/// every kind of stop, once each.
///
/// Fails by: a point, scenario or kind dropped from the generation, or a cell
/// generated twice.
#[test]
fn the_stop_matrix_covers_every_point_scenario_and_kind() {
    let cases = cases();
    let matrix = stop_matrix(&cases);
    assert_eq!(
        matrix.len(),
        cases.point.len() * SCENARIOS.len() * STOPS.len()
    );
    let unique: BTreeSet<&Stop> = matrix.iter().collect();
    assert_eq!(unique.len(), matrix.len(), "no cell twice");
    for point in &cases.point {
        for scenario in SCENARIOS {
            for kind in STOPS {
                assert!(
                    matrix.iter().any(|stop| stop.point == point.id
                        && stop.scenario == scenario
                        && stop.kind == kind),
                    "{} {scenario} {kind}",
                    point.id
                );
            }
        }
    }
}

/// X6b: a lap stopped at K2 or K3 by the engine's stop seam, or at K6 by the
/// first unit's hold, is killed there; the same command again writes the
/// step's record and runs every unit (`ran` = 2), and a run after that, at the
/// same head, writes none (`records=0`) and runs nothing.
///
/// K4 (written locally, never pushed) and K5 (killed during the push) are
/// measured on the wired host: the next run leaves the record in the shared
/// store ([`record_published_after_a_stopped_push`]).
///
/// Fails by: a stop that leaves a half-written record the next run trusts, so
/// a unit is skipped (`ran` short), or a record written twice at one head.
#[cfg(target_os = "linux")]
fn record_after_a_stop(case: &Case) -> Outcome {
    let mut outcome = measured(&[]);
    let mut per_step: Option<String> = None;
    // EVERY STOP POINT AT ONCE (CLOUD-2904): each builds a fixture of its own
    // and shares nothing with another, so running them side by side changes no
    // counter; they are judged below in K2, K3, K6 order, as they ran.
    let (local, published) = std::thread::scope(|scope| {
        let local: Vec<_> = ["K2", "K3", "K6"]
            .into_iter()
            .map(|point| (point, scope.spawn(move || stopped_at(case, point))))
            .collect();
        let published: Vec<_> = ["K4", "K5"]
            .into_iter()
            .map(|point| scope.spawn(move || record_published_after_a_stopped_push(case, point)))
            .collect();
        (
            local
                .into_iter()
                .map(|(point, run)| (point, run.join().expect("a stop point")))
                .collect::<Vec<_>>(),
            published
                .into_iter()
                .map(|run| run.join().expect("a stop point"))
                .collect::<Vec<_>>(),
        )
    });
    for (point, (next, after, left_open)) in local {
        // ONE RECORD PER STEP AT HEAD, NONE COUNTED TWICE (the case author's
        // 6 Dec ruling, measured): before K6 nothing was written, so the next
        // run writes every step's record; from K6 on the killed lap left some
        // open (`left_open`, at least the held unit's step), which the next
        // run closes once, and it writes the records of steps the killed lap
        // never reached. Either way `records` is the fixture's step count.
        // THE STEP COUNT IS K2's OWN: stopped before any record was written,
        // its next run writes one per step; K3 and K6 must write that many.
        let next_records = next.counters.get("records").cloned();
        let steps = per_step.get_or_insert_with(|| next_records.clone().unwrap_or_default());
        let wrote_as_owed = next_records
            .as_deref()
            .is_some_and(|n| n != "0" && n == steps)
            && (point != "K6" || left_open > 0);
        let none = after.counters.get("records").map(String::as_str) == Some("0");
        let ran_all = next.counters.get("ran").map(String::as_str) == Some("2");
        let ran_none = after.counters.get("ran").map(String::as_str) == Some("0");
        if !ran_all || !ran_none || !none || !wrote_as_owed {
            outcome.broken.insert(String::from("ran"));
            // WHICH STOP, AND WHICH CLAUSE: the counters below are the last
            // point's, so a failure at K2 or K3 would otherwise read as K6's.
            outcome.counters.insert(
                format!("failed_{}", point.to_lowercase()),
                format!(
                    "ran_all={ran_all} ran_none={ran_none} none={none} \
                     wrote_as_owed={wrote_as_owed} next_records={next_records:?} \
                     left_open={left_open}"
                ),
            );
        }
        // THE JUDGE READS `ran` FROM THE NEXT RUN (`ran = |need|`) AND
        // `records` FROM THE ONE AFTER IT (`records=0`, the case author's 6 Dec
        // ruling), so each clause is measured on the run it is about.
        let after_records = after.counters.get("records").cloned();
        outcome.counters.extend(next.counters);
        if let Some(records) = after_records {
            outcome.counters.insert(String::from("records"), records);
        }
    }
    // K4 AND K5, judged as they always were.
    if published.iter().any(|held| !held) {
        outcome.broken.insert(String::from("ran"));
    }
    outcome
}

/// [`record_after_a_stop`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn record_after_a_stop(_: &Case) -> Outcome {
    unreachable!("record_after_a_stop holds a unix process boundary")
}

/// One X6b stop point among K2, K3 and K6 (K6 a held unit, the others an
/// engine stop): the lap killed there, then the next run and the one after it,
/// and how many start records the killed lap left open.
#[cfg(unix)]
fn stopped_at(case: &Case, point: &str) -> (Outcome, Outcome, usize) {
    use batten_facts::stop::{GO, REPORT, STOP};
    {
        let (dir, ledger) = fixture(&own(case, &format!("-{}", point.to_lowercase())));
        let root = dir.parent().expect("the fixture's root").to_path_buf();
        let (report, go) = (root.join("report"), root.join("go"));
        common::fifo(&report);
        common::fifo(&go);
        let mark = format!("x6b-{}-{}", point.to_lowercase(), std::process::id());
        let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
        let engine = [
            (STOP, point),
            (REPORT, report_path.as_ref()),
            (GO, go_path.as_ref()),
        ];
        let (unit, envs): (&str, &[(&str, &str)]) = if point == "K6" {
            (UNITS[0].step, &[])
        } else {
            ("", &engine)
        };
        let mut child = lap_held(&dir, &mark, (unit, false), (&report, &go), None, None, envs);
        let pid = std::fs::read_to_string(&report).expect("the stop reports");
        let pidfd = watch(&pid);
        child.kill().expect("SIGKILL the lap at its stop");
        child.wait().expect("reap the lap");
        let _ = rustix::process::kill_process(
            rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
            rustix::process::Signal::KILL,
        );
        await_gone(&pidfd);
        // THE START RECORDS THE KILLED LAP LEFT OPEN, counted in its own store:
        // the next run closes each once, and `records` must be exactly that.
        let head = common::git_in(&dir, &["rev-parse", "HEAD"]);
        let store = dir.join(".git").join("batten-records").join("units.redb");
        let left_open = batten_facts::unit_store::open(&store).map_or(0, |units| {
            units
                .scan(batten_facts::unit_store::STEP_AT_COMMIT)
                .unwrap_or_default()
                .iter()
                .filter(|row| String::from_utf8_lossy(&row.key).contains(head.trim()))
                .count()
        });
        let from = ran(&ledger, 0).len();
        let next = measure(&lap(&dir, &mark), &ledger, from);
        let from = ran(&ledger, 0).len();
        let after = measure(&lap(&dir, &mark), &ledger, from);
        (next, after, left_open)
    }
}

/// X6b at K4 (the record written locally, never pushed: the first lap runs
/// unwired) and K5 (killed during the push: one receive-pack that never
/// answers). The next run, wired and answered, runs every unit and leaves the
/// step's record at HEAD in the shared store.
#[cfg(target_os = "linux")]
fn record_published_after_a_stopped_push(case: &Case, point: &str) -> bool {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, &format!("-{}", point.to_lowercase()));
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(
        &name,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name(format!("ledger-{}", point.to_lowercase()));
    units_into(&one, &ledger);
    let state = common::scratch(&format!("{name}-state")).join("state");
    let mark = format!("{name}-{}", std::process::id());
    if point == "K4" {
        let first = lap(&one, &mark);
        assert!(first.status.success(), "{}", stderr(&first));
    } else {
        host.fault_on("/git-receive-pack", Fault::NeverAnswer);
        let root = one.parent().expect("the fixture's root").to_path_buf();
        let (report, go) = (root.join("report"), root.join("go"));
        common::fifo(&report);
        common::fifo(&go);
        let mut child = lap_held(
            &one,
            &mark,
            ("", false),
            (&report, &go),
            None,
            Some((&host, &state)),
            &[],
        );
        host.await_request("/git-receive-pack");
        child.kill().expect("SIGKILL the lap during its push");
        child.wait().expect("reap the lap");
    }
    let from = ran(&ledger, 0).len();
    let next = lap_wired(&one, &mark, (&host, &state), &["land", "verify"]);
    let ran_now = ran(&ledger, from).len();
    let head = common::git_in(&one, &["rev-parse", "HEAD"]);
    let slots = common::git_in(
        &state_git,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/batten/store/",
        ],
    );
    let published = slots.lines().any(|slot| {
        common::git_in(&state_git, &["ls-tree", "-r", "--name-only", slot])
            .lines()
            .filter_map(|path| path.strip_prefix("step_at_commit/"))
            .filter_map(|rest| rest.rsplit('/').next())
            .filter_map(|hex| {
                (0..hex.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
                    .collect::<Option<Vec<u8>>>()
            })
            .any(|key| String::from_utf8_lossy(&key).contains(head.trim()))
    });
    // `ran = |need|` (the spec): the next run owes exactly the units the
    // stopped lap did not run. K4's first lap ran every unit, so none; K5's
    // is killed at its first push, which a lap's graph makes as each node
    // passes (A8), so whatever ran before it holds its receipt locally.
    let owed = UNITS.len() - from;
    next.status.success() && ran_now == owed && published && procs_left(&mark) == 0
}

/// X6: a wired container's lap held at the first unit's start (K6), before any
/// unit ran; released, it ends by itself, and once its drain has settled the
/// shared store holds a `step_at_commit` row whose key names HEAD.
///
/// Fails by: a start record never handed to the drain (written only locally),
/// or a lap that waits on the store in front of a unit and never ends.
#[cfg(target_os = "linux")]
fn record_before_first_unit(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, "");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(
        &name,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name("ledger-x6");
    units_into(&one, &ledger);
    let state = common::scratch(&format!("{name}-state")).join("state");
    let root = one.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let mark = format!("{name}-{}", std::process::id());
    let first = UNITS[0].step;
    let mut child = lap_held(
        &one,
        &mark,
        (first, false),
        (&report, &go),
        None,
        Some((&host, &state)),
        &[],
    );
    let pid = std::fs::read_to_string(&report).expect("the held unit reports");
    let held_before = ran(&ledger, 0).is_empty();
    // ONCE THE DRAIN SETTLES (X6, the case author's 5 Dec ruling): the record
    // was handed to the drain before the held unit; the drain publishes it
    // without blocking the unit, and has settled once the lap ends by itself.
    // An event, never a clock: the release, then the lap's own exit.
    let pidfd = watch(&pid);
    std::fs::write(&go, "go\n").expect("release the held unit");
    let finished = child.wait().expect("the lap ends on its own");
    await_gone(&pidfd);
    let head = common::git_in(&one, &["rev-parse", "HEAD"]);
    let head = head.trim();
    let slots = common::git_in(
        &state_git,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/batten/store/",
        ],
    );
    let recorded = slots.lines().any(|slot| {
        common::git_in(&state_git, &["ls-tree", "-r", "--name-only", slot])
            .lines()
            .filter_map(|path| path.strip_prefix("step_at_commit/"))
            .filter_map(|rest| rest.rsplit('/').next())
            .filter_map(|hex| {
                (0..hex.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
                    .collect::<Option<Vec<u8>>>()
            })
            .any(|key| String::from_utf8_lossy(&key).contains(head))
    });
    let mut outcome = measured(&[]);
    if !recorded || !held_before || !finished.success() || procs_left(&mark) != 0 {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`record_before_first_unit`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(target_os = "linux"))]
fn record_before_first_unit(_: &Case) -> Outcome {
    unreachable!("record_before_first_unit holds a unix process boundary")
}

/// X12: a wired container laps (`land verify`) with `fault` on the lap's first
/// receive-pack, then the same command again; the store's entries after,
/// counted per table, across every ref under the state repository. Counts,
/// not ids or paths: an entry's bytes carry when it was minted and its key
/// the fixture's own directory, so two clean laps of two fixtures agree in
/// how many entries each table holds and in nothing finer.
fn stopped_push(
    case: &Case,
    label: &str,
    fault: Option<crate::common::state_host::Fault>,
) -> Vec<String> {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, &format!("-{label}"));
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(
        &name,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name(format!("ledger-{label}"));
    units_into(&one, &ledger);
    let state = common::scratch(&format!("{name}-state")).join("state");
    let mark = format!("{name}-{}", std::process::id());
    if let Some(fault) = fault {
        host.fault_on("/git-receive-pack", fault);
    }
    let _ = lap_wired(&one, &mark, (&host, &state), &["land", "verify"]);
    let again = lap_wired(&one, &mark, (&host, &state), &["land", "verify"]);
    assert!(again.status.success(), "{label}: {}", stderr(&again));
    let refs = common::git_in(&state_git, &["for-each-ref", "--format=%(refname)"]);
    // UNIQUE PATHS PER TABLE: a row a retry pushes into a second slot is the
    // same row, so it is one entry; what a table holds is how many distinct
    // rows it carries.
    let mut tables: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for reference in refs.lines() {
        for path in common::git_in(&state_git, &["ls-tree", "-r", "--name-only", reference]).lines()
        {
            let table = path.split('/').next().unwrap_or(path).to_owned();
            tables.entry(table).or_default().insert(path.to_owned());
        }
    }
    tables
        .into_iter()
        .map(|(table, rows)| format!("{table}={}", rows.len()))
        .collect()
}

/// E1, E2: one container laps the target tip and publishes; a fresh container
/// pulls, cuts a branch there, changes `f-a`'s file when `change`, and laps.
fn off_target(case: &Case, change: bool) -> Outcome {
    off_target_over(case, change, ("", &[]), |_, _| {})
}

/// [`off_target`], with `before_measure` applied to the second container and
/// the host's state repository after the pull, before the measured lap.
fn off_target_over(
    case: &Case,
    change: bool,
    (label, how): (&str, &[&str]),
    before_measure: impl FnOnce(&Path, &Path),
) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{
        ORIGIN_PATH, STATE_PATH, state_repo, wired_clone, wired_second, wired_second_as,
    };
    let tag = |suffix: &str| own(case, &format!("{label}{suffix}"));
    let origin = state_repo(&tag("-origin"));
    let state_git = state_repo(&tag(""));
    let host = https_host(
        &tag(""),
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(&tag(""), &host);
    let ledger = one.with_file_name(format!("ledger-{}", case.id));
    units_into(&one, &ledger);
    // THE TARGET IS THE LAPPED TIP: `main`, the merge target, is moved to H,
    // so a branch cut in the second container starts at the target's tip.
    common::git_in(&one, &["branch", "-f", "main", "HEAD"]);
    let states = (
        common::scratch(&tag("-state-1")).join("state"),
        common::scratch(&tag("-state-2")).join("state"),
    );
    let first = lap_wired(&one, &case.id, (&host, &states.0), &["land", "verify"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let published = lap_wired(&one, &case.id, (&host, &states.0), &["receipt", "publish"]);
    assert!(published.status.code().is_some(), "{}", stderr(&published));
    let two = if how.is_empty() {
        wired_second(&tag(""), &one, &host)
    } else {
        wired_second_as(&tag(""), &one, &host, how)
    };
    let pulled = lap_wired(&two, &case.id, (&host, &states.1), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    common::git_in(&two, &["checkout", "-q", "-b", "feature"]);
    if change {
        commit_file(&two, UNITS[0].file, "changed on the branch\n");
    }
    before_measure(&two, &state_git);
    let from = ran(&ledger, 0).len();
    let out = lap_wired(&two, &case.id, (&host, &states.1), &["land", "verify"]);
    let mut outcome = measure(&out, &ledger, from);
    let expected: &[&str] = if change { &[UNITS[0].step] } else { &[] };
    if ran(&ledger, from) != expected {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// X7: a torn local store with the store reachable.
fn torn_store_refetched(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, "");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name("ledger-x7");
    units_into(&one, &ledger);
    let state = common::scratch(&own(case, "-state")).join("state");
    let first = lap_wired(&one, "X7", (&host, &state), &["land", "verify"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let published = lap_wired(&one, "X7", (&host, &state), &["receipt", "publish"]);
    assert!(published.status.code().is_some(), "{}", stderr(&published));
    let store = one.join(".git").join("batten-records").join("units.redb");
    let bytes = std::fs::read(&store).expect("the local store");
    std::fs::write(&store, &bytes[..bytes.len() / 2]).expect("tear the local store");
    let from = ran(&ledger, 0).len();
    let out = lap_wired(&one, "X7", (&host, &state), &["land", "verify"]);
    let mut outcome = measure(&out, &ledger, from);
    let set_aside = store.with_file_name("units.redb.torn").exists();
    outcome.counters.insert(
        String::from("set_aside"),
        usize::from(set_aside).to_string(),
    );
    if !out.status.success()
        || !set_aside
        || !ran(&ledger, from).is_empty()
        || outcome.counters.get("unpushed").is_some_and(|n| n != "0")
    {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// Kill a held lap and the process holding at the stop it reported. A lap
/// that exits before it reaches the stop wakes the reader itself, and its
/// stderr comes back as the error instead of a hang.
#[cfg(unix)]
fn kill_at_stop(child: std::process::Child, report: &Path) -> Result<(), String> {
    let lap =
        rustix::process::Pid::from_raw(i32::try_from(child.id()).expect("a pid")).expect("a pid");
    let waiter = {
        let report = report.to_path_buf();
        std::thread::spawn(move || {
            use batten::capture::StreamedChild as _;
            use std::os::unix::fs::OpenOptionsExt as _;
            let out = child.streamed_wait();
            // NON-BLOCKING: with no reader left (the stop was reached and
            // read), the open fails at once rather than waiting for one.
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed())
                .open(&report);
            out
        })
    };
    let pid = std::fs::read_to_string(report).expect("the stop reports");
    if pid.trim().is_empty() {
        let out = waiter.join().expect("the lap's waiter");
        return Err(out.map_or_else(|e| e.to_string(), |out| stderr(&out)));
    }
    let pidfd = watch(&pid);
    let _ = rustix::process::kill_process(lap, rustix::process::Signal::KILL);
    let _ = waiter.join();
    let _ = rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid.trim().parse().expect("a pid")).expect("a pid"),
        rustix::process::Signal::KILL,
    );
    await_gone(&pidfd);
    Ok(())
}

/// [`kill_at_stop`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn kill_at_stop(_: std::process::Child, _: &Path) -> Result<(), String> {
    unreachable!("kill_at_stop holds a unix process boundary")
}

/// The pid a held stop writes to `report`, or `None` when the lap `lap_pid`
/// exits before any stop reports. A bare read of the fifo blocks until a
/// writer opens it, so a lap that exits first left X9 hanging until nextest's
/// 1200 s timeout; a watcher on the lap's pidfd opens the fifo once the lap is
/// gone, which ends the read empty instead.
#[cfg(unix)]
fn report_or_exit(lap_pid: u32, report: &Path) -> Option<String> {
    let watched = watch(&lap_pid.to_string());
    let wake = report.to_path_buf();
    std::thread::spawn(move || {
        use std::os::unix::fs::OpenOptionsExt as _;
        await_gone(&watched);
        // NON-BLOCKING: with the reader already gone, the open fails at once.
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed())
            .open(&wake);
    });
    let pid = std::fs::read_to_string(report).expect("the stop reports");
    (!pid.trim().is_empty()).then_some(pid)
}

/// X8: a lap killed inside a retention pass, and one killed inside a slot
/// publish; each followed by two laps that must both exit green.
fn stopped_retention_and_publish(case: &Case) -> Outcome {
    let mut outcome = stopped_retention(case);
    let published = stopped_publish(case);
    outcome.counters.extend(published.counters);
    outcome.broken.extend(published.broken);
    outcome
}

/// X8 at K14, judged in a test of its own (CLOUD-2904): three branches of
/// groups, then a budget of one byte, killed in the retention pass.
fn stopped_retention(case: &Case) -> Outcome {
    use batten_facts::stop::{GO, REPORT, STOP};
    let mut outcome = measured(&[]);
    // K14: three branches of groups, then a budget of one byte.
    let (dir, ledger) = fixture(&own(case, "-k14"));
    let mark = format!("x8-k14-{}", std::process::id());
    for branch in ["b1", "b2", "b3"] {
        common::git_in(&dir, &["checkout", "-qb", branch]);
        commit_file(&dir, UNITS[0].file, &format!("{branch}\n"));
        let out = lap(&dir, &mark);
        assert!(out.status.success(), "{}", stderr(&out));
    }
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    common::write(
        &dir,
        "batten.toml",
        &format!("{config}\n[records]\nbudget = 1\n"),
    );
    common::git_in(&dir, &["commit", "-qam", "a budget of one byte"]);
    let root = dir.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report"), root.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, "K14"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    kill_at_stop(
        lap_held(&dir, &mark, ("", false), (&report, &go), None, None, &envs),
        &report,
    )
    .unwrap_or_else(|why| panic!("the lap never reached its stop: {why}"));
    for _ in 0..2 {
        let from = ran(&ledger, 0).len();
        let out = lap(&dir, &mark);
        let next = measure(&out, &ledger, from);
        if !out.status.success() {
            outcome.broken.insert(String::from("behaviour"));
            outcome
                .counters
                .insert(String::from("k14_lap_stderr"), stderr(&out));
        }
        outcome.counters.extend(next.counters);
    }
    outcome
}

/// X8 at K15, judged in a test of its own (CLOUD-2904): a wired lap killed
/// before its slot's compare-and-swap; then two swaps of one slot at once
/// over the same host.
fn stopped_publish(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    use batten_facts::stop::{GO, REPORT, STOP};
    let mut outcome = measured(&[]);
    // K15: a wired lap killed before its slot's compare-and-swap.
    let name = own(case, "-k15");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name("ledger-x8");
    units_into(&one, &ledger);
    let state = common::scratch(&own(case, "-k15-state")).join("state");
    let root = one.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report-k15"), root.join("go-k15"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, "K15"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    kill_at_stop(
        lap_held(
            &one,
            "X8",
            ("", false),
            (&report, &go),
            None,
            Some((&host, &state)),
            &envs,
        ),
        &report,
    )
    .unwrap_or_else(|why| panic!("the lap never reached its stop: {why}"));
    for _ in 0..2 {
        let out = lap_wired(&one, "X8", (&host, &state), &["land", "verify"]);
        let next = measure(&out, &ledger, 0);
        if !out.status.success() || next.counters.get("unpushed").is_some_and(|n| n != "0") {
            outcome.broken.insert(String::from("behaviour"));
            outcome.counters.insert(
                String::from("k15_lap"),
                format!(
                    "code={:?} unpushed={:?}",
                    out.status.code(),
                    next.counters.get("unpushed")
                ),
            );
        }
    }
    // TWO SWAPS OF ONE SLOT AT ONCE: two clones, each a branch of its own,
    // lapping together; a third that pulls holds every step row of both.
    if !two_swaps_keep_the_union(case, &one, &host) {
        outcome.broken.insert(String::from("behaviour"));
        outcome
            .counters
            .insert(String::from("union"), String::from("lost"));
    }
    outcome
}

/// X8's race: `one` and a second clone lap at once on branches of their own.
fn two_swaps_keep_the_union(
    case: &Case,
    one: &Path,
    host: &crate::common::state_host::Host,
) -> bool {
    use crate::receipt_publish::wired_second;
    use batten_facts::unit_store::STEP;
    let two = wired_second(&own(case, "-two"), one, host);
    let clones = [(one.to_path_buf(), "x8-one"), (two, "x8-two")];
    for (dir, branch) in &clones {
        common::git_in(dir, &["checkout", "-q", "-b", branch]);
        commit_file(dir, UNITS[0].file, &format!("{branch}\n"));
    }
    let green = std::thread::scope(|scope| {
        let laps: Vec<_> = clones
            .iter()
            .enumerate()
            .map(|(n, (dir, _))| {
                scope.spawn(move || {
                    let state = common::scratch(&own(case, &format!("-race-{n}"))).join("state");
                    let out = lap_wired(dir, "X8", (host, &state), &["land", "verify"]);
                    out.status.success() && stdout_or_err_unpushed_zero(&out)
                })
            })
            .collect();
        laps.into_iter().all(|lap| lap.join().unwrap_or(false))
    });
    let three = wired_second(&own(case, "-three"), one, host);
    let state = common::scratch(&own(case, "-three-state")).join("state");
    let pulled = lap_wired(&three, "X8", (host, &state), &["receipt", "pull"]);
    let store = |dir: &Path| dir.join(".git").join("batten-records").join("units.redb");
    let union = rows_but_stamps(&store(&three));
    let held = union.get(STEP).cloned().unwrap_or_default();
    let missing: Vec<String> = clones
        .iter()
        .flat_map(|(dir, branch)| {
            rows_but_stamps(&store(dir))
                .get(STEP)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|row| !held.contains(row) && !checkout_slot(row))
                .map(move |row| format!("{branch}: {row:?}"))
                .collect::<Vec<_>>()
        })
        .collect();
    green && pulled.status.success() && missing.is_empty()
}

/// Whether a step-table row is one checkout's own slot (`<step>\0<family>@<checkout>`).
///
/// A SLOT IS NO SHARED FACT (X8): its key names the checkout that wrote it, so
/// no other container could read it, and a slot written after a lap's last
/// drain stays local. The union two racing swaps must keep is of what
/// containers share: receipts and step records.
fn checkout_slot((key, _): &(Vec<u8>, Vec<u8>)) -> bool {
    key.windows(2).any(|pair| pair == b"@/")
}

/// A lap's own report says nothing was left unpushed.
fn stdout_or_err_unpushed_zero(out: &Output) -> bool {
    let text = format!("{}{}", stdout(out), stderr(out));
    !text.contains("unpushed=")
        || text
            .lines()
            .rfind(|l| l.contains("unpushed="))
            .is_some_and(|l| l.contains("unpushed=0"))
}

/// What a killed lap may leave that the next run must clear: a worktree
/// entry whose checkout is gone, a lock file under the git dir, a dirty
/// checkout. Each is one count.
#[cfg(unix)]
fn leftovers(dir: &Path) -> usize {
    let stale = common::git_in(dir, &["worktree", "prune", "--dry-run", "-v"]);
    let git_dir = dir.join(".git");
    let locks = ["index.lock", "HEAD.lock", "config.lock"]
        .iter()
        .filter(|name| git_dir.join(name).exists())
        .count();
    let dirty = common::git_in(dir, &["status", "--porcelain"]);
    usize::from(!stale.trim().is_empty()) + locks + usize::from(!dirty.trim().is_empty())
}

/// X9's worktree kinds: `land lap --hold` in a wired container, killed at the
/// stop `kind` names (K16 at `WT1`, as the lap provisions its worktree; K17 as
/// a red lap removes it), then the same command again. `true` when that run
/// exits green and leaves no worktree, lock or dirt behind.
///
/// A WORKTREE IS A LAP'S, never `land verify`'s: the arm drove `verify`, which
/// provisions none, so neither stop could be reached and the kind failed with
/// an empty stderr.
#[cfg(unix)]
fn worktree_stop_cleared(
    case: &Case,
    kind: &str,
    (report, go): (&Path, &Path),
) -> Result<(), String> {
    use batten_facts::stop::{GO, REPORT, STOP};
    let pool = Pool::new(&format!("{}-{kind}", case.id.to_lowercase()));
    let (dir, state) = pool.container();
    // A CHECKOUT THAT LANDS HAS AN IDENTITY: `land lap` carries its own receipt
    // under the identity git would stamp, and refuses an unattributable one.
    common::git_in(&dir, &["config", "user.name", "Conformance"]);
    common::git_in(
        &dir,
        &["config", "user.email", "conformance@example.invalid"],
    );
    let branch = common::git_in(&dir, &["branch", "--show-current"]);
    let point = if kind == "k16" { "WT1" } else { "K17" };
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("config");
    if kind == "k17" {
        // A RED LAP REMOVES ITS WORKTREE: a step that always fails.
        common::write(
            &dir,
            "batten.toml",
            &format!("{config}\n[[step]]\nid = \"red\"\ngroup = \"lap\"\nrun = [\"false\"]\n"),
        );
        common::git_in(&dir, &["commit", "-qam", "a step that always fails"]);
    }
    push_to_origin(&pool, &dir, &format!("HEAD:{branch}"));
    let tag = format!("x9-{kind}-{}", std::process::id());
    let args = ["land", "lap", "--hold"];
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, point),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
        ("LAND_ENTRY_GATES", ""),
    ];
    let mut command = lap_wired_command(&dir, &tag, (&pool.host, &state), &args, &envs);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let held = command.spawn().expect("start the held lap");
    kill_at_stop(held, report)
        .unwrap_or_else(|why| panic!("{kind}: the lap never reached {point}: {why}"));
    if kind == "k17" {
        common::write(&dir, "batten.toml", &config);
        common::git_in(&dir, &["commit", "-qam", "the failing step removed"]);
        push_to_origin(&pool, &dir, &format!("HEAD:{branch}"));
    }
    let again = lap_wired_env(
        &dir,
        &tag,
        (&pool.host, &state),
        &args,
        &[("LAND_ENTRY_GATES", "")],
    );
    if again.status.success() && leftovers(&dir) == 0 {
        return Ok(());
    }
    Err(format!(
        "exit {:?}, left [{}]: {}",
        again.status.code(),
        leftover_kinds(&dir),
        stderr(&again)
            .lines()
            .filter(|line| !line.contains("step counters"))
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .join(" | ")
    ))
}

/// Whether `pid` is a running process: present, and in a state other than a
/// zombie's (`Z`) or a dead one's (`X`).
#[cfg(unix)]
fn running(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().next().map(str::to_owned))
        })
        .is_some_and(|state| state != "Z" && state != "X")
}

/// [`leftovers`], each kind named: `stale-worktree`, a lock file's name, `dirty`.
#[cfg(unix)]
fn leftover_kinds(dir: &Path) -> String {
    let mut kinds = Vec::new();
    let stale = common::git_in(dir, &["worktree", "prune", "--dry-run", "-v"]);
    if !stale.trim().is_empty() {
        kinds.push(String::from("stale-worktree"));
    }
    for name in ["index.lock", "HEAD.lock", "config.lock"] {
        if dir.join(".git").join(name).exists() {
            kinds.push(name.to_owned());
        }
    }
    if !common::git_in(dir, &["status", "--porcelain"])
        .trim()
        .is_empty()
    {
        kinds.push(String::from("dirty"));
    }
    kinds.join(",")
}

/// X9: each stop killed, then one run; `manual` counts the kinds whose next
/// run did not exit green or left something behind.
#[cfg(unix)]
fn leftovers_cleared(case: &Case, kinds: &[&str]) -> Outcome {
    let mut outcome = measured(&[]);
    let mut manual = 0;
    for &kind in kinds {
        let (dir, ledger) = fixture(&own(case, &format!("-{kind}")));
        let mark = format!("x9-{kind}-{}", std::process::id());
        let root = dir.parent().expect("the fixture's root").to_path_buf();
        let (report, go) = (root.join("report"), root.join("go"));
        common::fifo(&report);
        common::fifo(&go);
        let mut held_pid = None;
        if matches!(kind, "k16" | "k17") {
            if let Err(why) = worktree_stop_cleared(case, kind, (&report, &go)) {
                manual += 1;
                outcome.counters.insert(format!("manual_{kind}"), why);
            }
            continue;
        }
        if kind == "k18" {
            {
                // THE PARENT ONLY: the held unit child stays alive.
                let mut child = lap_held(
                    &dir,
                    &mark,
                    (UNITS[0].step, false),
                    (&report, &go),
                    None,
                    None,
                    &[],
                );
                let pid = report_or_exit(child.id(), &report);
                child.kill().expect("SIGKILL the lap's parent");
                let out =
                    batten::capture::StreamedChild::streamed_wait(child).expect("reap the parent");
                let pid = pid.unwrap_or_else(|| {
                    panic!("the lap exited before its unit reported: {}", stderr(&out))
                });
                held_pid = pid.trim().parse::<i32>().ok();
            }
        } else {
            {
                let first = lap(&dir, &mark);
                assert!(first.status.success(), "{}", stderr(&first));
                // THE CHANGE IS COMMITTED FIRST: git refuses its own `add` while
                // the planted lock stands, so the leftovers come after it.
                commit_file(&dir, UNITS[0].file, "changed after the stop\n");
                let git_dir = dir.join(".git");
                std::fs::write(git_dir.join("index.lock"), "").expect("a git child's lock file");
                let half = git_dir.join("worktrees").join("batten-lap-half");
                std::fs::create_dir_all(&half).expect("a half-made worktree entry");
                std::fs::write(half.join("gitdir"), "/nonexistent/.git\n").expect("its gitdir");
            }
        }
        let from = ran(&ledger, 0).len();
        let out = lap(&dir, &mark);
        let next = measure(&out, &ledger, from);
        // A ZOMBIE IS NO SURVIVOR: killed, it waits only for whichever
        // ancestor it was reparented to, and `kill(pid, 0)` still answers for
        // it. A survivor is a process whose state is not `Z` or `X`.
        let survivor = held_pid.is_some_and(running);
        if let Some(pid) = held_pid.and_then(rustix::process::Pid::from_raw) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
        }
        let left = leftovers(&dir);
        let named = leftover_kinds(&dir);
        if !out.status.success() || survivor || left != 0 {
            manual += 1;
            outcome.counters.insert(
                format!("manual_{kind}"),
                format!(
                    "green={} survivor={survivor} leftovers={left} {named}",
                    out.status.success()
                ),
            );
        }
        outcome.counters.extend(next.counters);
    }
    outcome
        .counters
        .insert(String::from("manual"), manual.to_string());
    if manual != 0 {
        outcome.broken.insert(String::from("manual"));
    }
    outcome
}

/// [`leftovers_cleared`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn leftovers_cleared(_: &Case, _: &[&str]) -> Outcome {
    unreachable!("leftovers_cleared holds a unix process boundary")
}

/// X10: the first lap held at its first unit; the second started beside it
/// (at the same head for K20, at a new commit for K20b); then the first
/// released.
fn two_laps_at_once(case: &Case) -> Outcome {
    use std::io::Write as _;
    let mut outcome = measured(&[]);
    for kind in ["k20", "k20b"] {
        let (dir, ledger) = fixture(&own(case, &format!("-{kind}")));
        let mark = format!("x10-{kind}-{}", std::process::id());
        let root = dir.parent().expect("the fixture's root").to_path_buf();
        let (report, go) = (root.join("report"), root.join("go"));
        common::fifo(&report);
        common::fifo(&go);
        let first = lap_held(
            &dir,
            &mark,
            (UNITS[0].step, false),
            (&report, &go),
            None,
            None,
            &[],
        );
        let _ = std::fs::read_to_string(&report).expect("the first lap holds");
        if kind == "k20b" {
            commit_file(&dir, UNITS[1].file, "a new commit, the old lap alive\n");
        }
        let second = std::thread::scope(|scope| {
            let second = scope.spawn(|| lap(&dir, &mark));
            std::fs::OpenOptions::new()
                .write(true)
                .open(&go)
                .and_then(|mut fifo| fifo.write_all(b"g"))
                .expect("release the first lap");
            second.join().expect("the second lap")
        });
        let first = batten::capture::StreamedChild::streamed_wait(first).expect("the first lap");
        let codes = [first.status.code(), second.status.code()];
        let proceeded = codes.iter().filter(|code| **code == Some(0)).count();
        let store = dir.join(".git").join("batten-records").join("units.redb");
        let opens = batten_facts::unit_store::open(&store).is_ok();
        // I1, I2: every unit of the head the laps ended at holds a receipt,
        // so a third lap there runs nothing and exits green.
        let from = ran(&ledger, 0).len();
        let third = lap(&dir, &mark);
        let settled = third.status.success() && ran(&ledger, from).is_empty();
        if codes.contains(&Some(2)) || proceeded == 0 || !opens || !settled {
            outcome.broken.insert(String::from("behaviour"));
        }
        outcome
            .counters
            .insert(format!("proceeded_{kind}"), proceeded.to_string());
    }
    outcome
}

/// X7 at K3: a wired lap killed inside a put, then the same lap again.
fn killed_mid_put(case: &Case) -> bool {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    use batten_facts::stop::{GO, REPORT, STOP};
    let name = own(case, "-k3");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name("ledger-x7-k3");
    units_into(&one, &ledger);
    let state = common::scratch(&own(case, "-k3-state")).join("state");
    let root = one.parent().expect("the fixture's root").to_path_buf();
    let (report, go) = (root.join("report-k3"), root.join("go-k3"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_path, go_path) = (report.to_string_lossy(), go.to_string_lossy());
    let envs = [
        (STOP, "K3"),
        (REPORT, report_path.as_ref()),
        (GO, go_path.as_ref()),
    ];
    kill_at_stop(
        lap_held(
            &one,
            "X7",
            ("", false),
            (&report, &go),
            None,
            Some((&host, &state)),
            &envs,
        ),
        &report,
    )
    .unwrap_or_else(|why| panic!("the lap never reached its stop: {why}"));
    let store = one.join(".git").join("batten-records").join("units.redb");
    let before = rows_but_stamps(&store);
    let out = lap_wired(&one, "X7", (&host, &state), &["land", "verify"]);
    let next = measure(&out, &ledger, 0);
    let after = rows_but_stamps(&store);
    let kept = before.iter().all(|(table, rows)| {
        rows.iter()
            .all(|row| after.get(table).is_some_and(|now| now.contains(row)))
    });
    out.status.success()
        && kept
        && !store.with_file_name("units.redb.torn").exists()
        && next.counters.get("unpushed").map(String::as_str) == Some("0")
}

/// X7b: a torn local store with the store unreachable.
fn torn_store_unreachable(case: &Case) -> Outcome {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, "");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name("ledger-x7b");
    units_into(&one, &ledger);
    let state = common::scratch(&own(case, "-state")).join("state");
    let first = lap_wired(&one, "X7b", (&host, &state), &["land", "verify"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let store = one.join(".git").join("batten-records").join("units.redb");
    let bytes = std::fs::read(&store).expect("the local store");
    std::fs::write(&store, &bytes[..bytes.len() / 2]).expect("tear the local store");
    for _ in 0..256 {
        host.fault_on("git-upload-pack", Fault::Fail);
        host.fault_on("git-receive-pack", Fault::Fail);
    }
    let from = ran(&ledger, 0).len();
    let out = lap_wired(&one, "X7b", (&host, &state), &["land", "verify"]);
    let mut outcome = measure(&out, &ledger, from);
    // EVERY UNIT IS A CANDIDATE, AND EACH SKIP IS JUSTIFIED (I8): a unit
    // not run is one a step record in git still answers at this unchanged
    // tree. The lap need not open the torn store at all; X7 asserts the
    // set-aside where the lap does.
    let records = outcome
        .counters
        .get("records")
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(0);
    outcome.counters.insert(
        String::from("exit"),
        format!(
            "{:?} {}",
            out.status.code(),
            stderr(&out)
                .lines()
                .filter(|line| !line.contains("step counters"))
                .collect::<Vec<_>>()
                .join(" | ")
        ),
    );
    // NOT GREEN IS T4's VERDICT, NOT A REFUSAL: the store is unreachable for
    // the whole lap, so its rows stay unexported and the lap exits 2 on that
    // line alone. Any deny, or an exit 2 for anything else, is a refusal.
    let refused = stderr(&out).contains("deny")
        || (out.status.code() == Some(2) && !stderr(&out).contains("receipts unexported"))
        || !matches!(out.status.code(), Some(0 | 2));
    if refused || ran(&ledger, from).len() + records < UNITS.len() {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// X13: a row the store refuses every time.
#[cfg(unix)]
fn store_refuses_a_row(case: &Case) -> Outcome {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    use std::os::unix::fs::PermissionsExt as _;
    let name = own(case, "");
    let origin = state_repo(&format!("{name}-origin"));
    let state_git = state_repo(&name);
    let hook = state_git.join("hooks").join("pre-receive");
    std::fs::create_dir_all(hook.parent().expect("hooks")).expect("hooks dir");
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\nwhile read old new ref; do\n  for blob in $(git ls-tree -r \"$new\" | cut -f1 | cut -d' ' -f3); do\n    if git cat-file -p \"$blob\" | grep -q '{}'; then echo 'rejected: a row this store refuses'; exit 1; fi\n  done\ndone\n",
            UNITS[1].step
        ),
    )
    .expect("write the store's rule");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))
        .expect("make the rule executable");
    let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
    let one = wired_clone(&name, &host);
    let ledger = one.with_file_name("ledger-x13");
    units_into(&one, &ledger);
    let state = common::scratch(&own(case, "-state")).join("state");
    let out = lap_wired(&one, "X13", (&host, &state), &["land", "verify"]);
    let mut outcome = measure(&out, &ledger, 0);
    outcome.counters.insert(
        String::from("manual"),
        usize::from(!out.status.success()).to_string(),
    );
    let dropped = outcome
        .counters
        .get("dropped")
        .and_then(|dropped| dropped.parse::<u64>().ok())
        .unwrap_or(0);
    if dropped == 0 || outcome.counters.get("unpushed").map(String::as_str) != Some("0") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`store_refuses_a_row`] off its platform: its subject, a held or killed process, is
/// unix's, so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
fn store_refuses_a_row(_: &Case) -> Outcome {
    unreachable!("store_refuses_a_row holds a unix process boundary")
}

/// X15's network kinds: for each, a lap whose first store read and first push
/// fail that way, then the same command again. The second lap exits green
/// with nothing unpushed; `manual` counts the kinds that needed more. Then
/// the local kinds, no file handles and disk full, the same way; a local I/O
/// error is not replayed here.
fn operations_fail(case: &Case) -> Outcome {
    use crate::common::state_host::Fault;
    let mut manual = 0;
    let mut broken = false;
    let mut unbitten = Vec::new();
    std::thread::scope(|scope| {
        // THE REMOTE KINDS AT ONCE (CLOUD-2904): each builds its own host,
        // clone and state under a name of its own, and its laps are processes
        // with their own environment, so no kind reads another's. Each kind's
        // verdict is the same.
        let remotes: Vec<_> = [
            ("fail", Fault::Fail),
            ("rate", Fault::RateLimited),
            ("expired", Fault::Expired),
            ("reset", Fault::Reset),
        ]
        .into_iter()
        .map(|(label, fault)| scope.spawn(move || remote_kind(case, label, fault)))
        .collect();
        // THE LOCAL KINDS ONE AT A TIME, beside the remote ones: each bites
        // the lap's own process (its handles, its mount, its store's stop
        // seam), and run beside each other one of them did not bite.
        for label in ["handles", "full", "io"] {
            let (red, unpushed, unbit) = local_kind(case, label);
            manual += usize::from(red);
            broken |= unpushed;
            unbitten.extend(unbit);
        }
        for handle in remotes {
            let (red, unpushed) = handle.join().expect("a remote kind");
            manual += usize::from(red);
            broken |= unpushed;
        }
    });
    let mut outcome = measured(&[("manual", &manual.to_string())]);
    if broken {
        outcome.broken.insert(String::from("behaviour"));
    }
    if !unbitten.is_empty() {
        outcome.broken.insert(String::from("scenario"));
        // WHICH KIND RIDES THE VERDICT, as D13's round does.
        outcome
            .counters
            .insert(String::from("unbitten"), unbitten.join(","));
    }
    outcome
}

/// One X15 network kind: a lap whose first store read and first push fail by
/// `fault`, then the same command again. Whether the second is red, and
/// whether it left anything unpushed.
fn remote_kind(case: &Case, label: &str, fault: crate::common::state_host::Fault) -> (bool, bool) {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    {
        let name = own(case, &format!("-{label}"));
        let origin = state_repo(&format!("{name}-origin"));
        let state_git = state_repo(&name);
        let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
        let one = wired_clone(&name, &host);
        let ledger = one.with_file_name(format!("ledger-{label}"));
        units_into(&one, &ledger);
        let state = common::scratch(&format!("{name}-state")).join("state");
        host.fault_on("git-upload-pack", fault);
        host.fault_on("/git-receive-pack", fault);
        let _ = lap_wired(&one, &name, (&host, &state), &["land", "verify"]);
        let again = lap_wired(&one, &name, (&host, &state), &["land", "verify"]);
        (
            !again.status.success(),
            engine_counters(&again).get("unpushed").map(String::as_str) != Some("0"),
        )
    }
}

/// One X15 local kind: the lap's own command runs out of file handles
/// (`prlimit`), or with its local store on a 16 KiB tmpfs in a mount
/// namespace of its own (disk full). The same command again, unwrapped, is
/// green with nothing unpushed. A local I/O error is the engine's stop seam in
/// its fail mode: the unit store's `put` (K3) returns one. Whether the second
/// lap is red, whether it left anything unpushed, and the kind if its fault
/// never bit.
fn local_kind(case: &Case, label: &'static str) -> (bool, bool, Option<&'static str>) {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let bin = common::batten_exe();
    {
        let name = own(case, &format!("-{label}"));
        let origin = state_repo(&format!("{name}-origin"));
        let state_git = state_repo(&name);
        let host = https_host(&name, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
        let one = wired_clone(&name, &host);
        let ledger = one.with_file_name(format!("ledger-{label}"));
        units_into(&one, &ledger);
        let records = one.join(".git").join("batten-records");
        std::fs::create_dir_all(&records).expect("the local store's directory");
        // FOUR HANDLES, NOT TWENTY (CLOUD-2904): twenty ran out only in the
        // units, which ran the whole test binary; the fixture's unit program
        // needs a few, and a lap then fit in twenty (and, by timing, in eight)
        // and the kind never bit. Four is the standard three and one more, so
        // the lap's own first opens run out.
        let wrapped = if label == "handles" {
            format!("prlimit --nofile=4 {bin} step graph run lap")
        } else if label == "io" {
            format!("{bin} step graph run lap")
        } else {
            format!(
                "unshare -rm sh -c 'mount -t tmpfs -o size=16k tmpfs {} && exec {bin} step graph run lap'",
                records.display()
            )
        };
        let state = common::scratch(&format!("{name}-state")).join("state");
        let faulted = lap_wired_env(
            &one,
            &name,
            (&host, &state),
            &["land", "verify"],
            &[
                ("LAND_VERIFY", wrapped.as_str()),
                (
                    batten_facts::stop::FAIL,
                    if label == "io" { "K3" } else { "" },
                ),
            ],
        );
        // A FAULT THAT DID NOT BITE MEASURED NOTHING: a wrapped lap that
        // exits green never met the failure, so the kind is unbuilt.
        let again = lap_wired(&one, &name, (&host, &state), &["land", "verify"]);
        // AN I/O ERROR ON A STORE WRITE IS NOT A RED (I8: nothing minted from
        // it): a green faulted lap met the failure when its units ran and no
        // record became durable. The next lap may still hit on the local
        // log's complete entry, which a failed store write does not undo.
        let faulted_err = stderr(&faulted);
        let unminted = faulted_err.contains("step counters records=0")
            && !faulted_err.contains("step counters records=1");
        (
            !again.status.success(),
            engine_counters(&again).get("unpushed").map(String::as_str) != Some("0"),
            (faulted.status.success() && !(label == "io" && unminted)).then_some(label),
        )
    }
}

/// The distinct rows the store at `state_git` holds across every ref, a
/// group's recency stamp aside: what `pushed` is read from (conformance P1c),
/// as `ran` is read from the units ledger. A row in two slots is one row.
fn store_rows(state_git: &Path) -> BTreeSet<String> {
    let refs = common::git_in(state_git, &["for-each-ref", "--format=%(refname)"]);
    refs.lines()
        .flat_map(|name| {
            common::git_in(state_git, &["ls-tree", "-r", "--name-only", name])
                .lines()
                .filter(|path| !path.starts_with("group/"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A1: a green lap at H in a pooled container wired to a store, then the
/// same container laps again. `compiles` from the shim's ledger, `pushed`
/// from what the store gained during the second lap.
fn same_head_again() -> Outcome {
    wired_again("a1", |_, _| {}, |_| {})
}

/// [`same_head_again`]'s body: a pooled container named `name`, `prepare`d
/// (given its directory and the pool's ledger), a green wired lap, `change`,
/// and a second lap measured, `compiles` and `pushed` included.
fn wired_again(
    name: &str,
    prepare: impl FnOnce(&Path, &Path),
    change: impl FnOnce(&Path),
) -> Outcome {
    let pool = Pool::new(name);
    let (dir, state) = pool.container();
    prepare(&dir, &pool.ledger);
    let compiles = pool.ledger.with_file_name(format!("compiles-{name}"));
    let shim = rustc_shim(
        &pool.ledger.with_file_name(format!("shim-root-{name}")),
        &compiles,
    );
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        [shim, bin]
            .into_iter()
            .chain(std::env::split_paths(&inherited)),
    )
    .expect("join PATH");
    let path = path.to_string_lossy().into_owned();
    let envs = [("PATH", path.as_str())];
    let tag = format!("{name}-{}", std::process::id());
    let verify = ["land", "verify"];
    let first = lap_wired_env(&dir, &tag, (&pool.host, &state), &verify, &envs);
    assert!(first.status.success(), "{}", stderr(&first));
    change(&dir);
    let from = ran(&pool.ledger, 0).len();
    let compiled_before = shim_lines(&compiles);
    let before = store_rows(&pool.state_git);
    let again = lap_wired_env(&dir, &tag, (&pool.host, &state), &verify, &envs);
    let mut outcome = measure(&again, &pool.ledger, from);
    outcome.counters.insert(
        String::from("compiles"),
        (shim_lines(&compiles) - compiled_before).to_string(),
    );
    let gained = store_rows(&pool.state_git).difference(&before).count();
    outcome
        .counters
        .insert(String::from("pushed"), gained.to_string());
    outcome
}

/// Which of `compared` differ between `full` and `other`, and what `other`
/// broke on: the name of an E11 comparison that failed.
fn differing(compared: &[&str], full: &Outcome, other: &Outcome) -> String {
    let moved: Vec<String> = compared
        .iter()
        .filter(|name| full.counters.get(**name) != other.counters.get(**name))
        .map(|name| {
            format!(
                "{name} {:?}->{:?}",
                full.counters.get(*name),
                other.counters.get(*name)
            )
        })
        .collect();
    format!("{} broke {:?}", moved.join(", "), other.broken)
}

/// E11's E3 sweep: a branch off an unlapped target commit runs both units,
/// in a full, a depth-1 and a blobless clone alike.
fn e3_partial(compared: &[&str], outcome: &mut Outcome) {
    // E3 the same way: a branch off an unlapped target commit runs both.
    let (full, others) = three_ways(&|label, how| unlapped_target((&format!("-{label}"), how)));
    for (label, other) in others {
        let label = format!("-{label}");
        if compared
            .iter()
            .any(|name| full.counters.get(*name) != other.counters.get(*name))
            || !other.broken.is_empty()
        {
            outcome.broken.insert(String::from("behaviour"));
            outcome
                .counters
                .insert(format!("e3{label}"), differing(compared, &full, &other));
        }
    }
}

/// E11's E1, E2, A2, E3 and D4: each run as a full, a depth-1 and a blobless second
/// container; the counters compared (`ran`, `keys`, `diffs`, `diff_base`, `records`)
/// must agree across the three.
/// D4 the same way: the whole rebase flow inside a partial clone, run as D4
/// itself (its flow branches on its id), under E11's own labels.
fn d4_partial(compared: &[&str], outcome: &mut Outcome) {
    let cases = cases();
    let d4 = cases
        .case
        .iter()
        .find(|row| row.id == "D4")
        .expect("the D4 case");
    let (full, others) = three_ways(&|label, how| {
        rebased_onto_lapped_target_as(d4, (&format!("-e11-{label}"), how))
    });
    for (label, other) in others {
        let label = format!("-e11-{label}");
        if compared
            .iter()
            .any(|name| full.counters.get(*name) != other.counters.get(*name))
            || other.broken != full.broken
        {
            outcome.broken.insert(String::from("behaviour"));
            outcome
                .counters
                .insert(format!("d4{label}"), differing(compared, &full, &other));
        }
    }
}

/// The parts E11 is judged in, one test each (CLOUD-2904): every part builds
/// fixtures of its own and shares nothing with another, so judging them apart
/// changes no counter, and the case holds exactly when every part does.
#[derive(Clone, Copy)]
enum E11 {
    /// E1 (`false`) or E2 (`true`).
    OffTarget(bool),
    /// A2 and F5, whose objects fetched are compared with each other.
    Pulled,
    /// D4.
    Rebased,
    /// E3.
    Moved,
}

/// Every part of E11, as one outcome: the case's `RUNS` row.
fn partial_clones(case: &Case) -> Outcome {
    let mut outcome = measured(&[]);
    for part in [
        E11::OffTarget(false),
        E11::OffTarget(true),
        E11::Pulled,
        E11::Rebased,
        E11::Moved,
    ] {
        let one = partial_clones_part(case, part);
        outcome.counters.extend(one.counters);
        outcome.broken.extend(one.broken);
    }
    outcome
}

/// One part of E11.
fn partial_clones_part(case: &Case, part: E11) -> Outcome {
    let mut outcome = measured(&[]);
    match part {
        E11::OffTarget(change) => off_target_partial(case, change, &mut outcome),
        E11::Pulled => pulled_partial(case, &mut outcome),
        E11::Rebased => d4_partial(&COMPARED, &mut outcome),
        E11::Moved => e3_partial(&COMPARED, &mut outcome),
    }
    outcome
}

/// The counters E11 compares across a full clone and a partial one.
const COMPARED: [&str; 5] = ["ran", "keys", "diffs", "diff_base", "records"];

/// The partial clone kinds E11 runs beside a full clone.
const CLONE_KINDS: [(&str, &[&str]); 2] = [
    ("depth", &["--depth", "1"]),
    ("blobless", &["--filter=blob:none"]),
];

/// `run` as a full clone and as each partial kind, all at once (CLOUD-2904):
/// each builds its own fixture under a suffix of its own and shares nothing
/// with another, so running them side by side changes no counter. The full
/// clone's outcome, then each partial kind's under its label.
fn three_ways(
    run: &(dyn Fn(&str, &[&str]) -> Outcome + Sync),
) -> (Outcome, Vec<(&'static str, Outcome)>) {
    std::thread::scope(|scope| {
        let full = scope.spawn(|| run("full", &[]));
        let others: Vec<_> = CLONE_KINDS
            .iter()
            .map(|&(label, how)| (label, scope.spawn(move || run(label, how))))
            .collect();
        (
            full.join().expect("a scenario"),
            others
                .into_iter()
                .map(|(label, handle)| (label, handle.join().expect("a scenario")))
                .collect(),
        )
    })
}

/// E1 (`change` false) or E2 (`change` true) in each clone kind: its counters
/// equal the full clone's, and it breaks nothing.
fn off_target_partial(case: &Case, change: bool, outcome: &mut Outcome) {
    let (full, others) = three_ways(&|label, how| {
        off_target_over(
            case,
            change,
            (&format!("-{label}-{change}"), how),
            |_, _| {},
        )
    });
    for (label, other) in others {
        if COMPARED
            .iter()
            .any(|name| full.counters.get(*name) != other.counters.get(*name))
            || !other.broken.is_empty()
        {
            outcome.broken.insert(String::from("behaviour"));
            outcome.counters.insert(
                format!("off_target_{label}_{change}"),
                differing(&COMPARED, &full, &other),
            );
        }
    }
}

/// A2 and F5 in each clone kind: a fresh container at H after a pull, on the
/// fixture's own branch and on the 2,000-commit one, runs nothing, and the
/// 2,000-commit one fetches no more objects than the fixture's own.
fn pulled_partial(case: &Case, outcome: &mut Outcome) {
    type Extend = Option<fn(&Path, &Path)>;
    let rows: [(&str, Extend); 2] = [("a2", None), ("f5", Some(scale_into))];
    let pulled: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = rows
            .into_iter()
            .map(|(row, extend)| {
                (
                    row,
                    scope.spawn(move || {
                        three_ways(&|label, how| {
                            scenario_a2_over(
                                case,
                                &[],
                                (&format!("-{row}-{label}"), how),
                                |dir, ledger| {
                                    if let Some(extend) = extend {
                                        extend(dir, ledger);
                                    }
                                },
                                |_, _| {},
                            )
                        })
                    }),
                )
            })
            .collect();
        handles
            .into_iter()
            .map(|(row, handle)| (row, handle.join().expect("a scenario")))
            .collect()
    });
    for (row, (full, others)) in pulled {
        for (label, other) in others {
            let label = format!("-{label}");
            outcome.counters.insert(
                format!("objects_{row}{label}"),
                other.counters.get("objects").cloned().unwrap_or_default(),
            );
            if COMPARED
                .iter()
                .any(|name| full.counters.get(*name) != other.counters.get(*name))
            {
                outcome.broken.insert(String::from("behaviour"));
                outcome
                    .counters
                    .insert(format!("{row}{label}"), differing(&COMPARED, &full, &other));
            }
        }
    }
    // OBJECTS FETCHED ARE THE ROW'S CONSTANT PLUS `Δ`: A2 and F5 sit at H
    // after a pull (`Δ` = 0), so a partial clone of the 2,000-commit branch
    // fetches no more than one of the fixture's own. A count that grew with
    // history (measured 7 Dec: 5 and 5 in both clone kinds) breaks it.
    for label in ["-depth", "-blobless"] {
        let objects = |row: &str| {
            outcome
                .counters
                .get(&format!("objects_{row}{label}"))
                .and_then(|count| count.parse::<u64>().ok())
        };
        match (objects("a2"), objects("f5")) {
            (Some(fixture), Some(scaled)) if scaled <= fixture => {}
            _ => {
                outcome.broken.insert(String::from("behaviour"));
            }
        }
    }
}

/// E3: the target moves past its lapped tip by a commit reaching `f-b`
/// (r = 1); a branch cut there changes `f-a`, and both run. The second
/// container is cloned with `how` (E11), under the pool name `e3{label}`.
fn unlapped_target((label, how): (&str, &[&str])) -> Outcome {
    let pool = Pool::new(&format!("e3{label}"));
    let tag = format!("e3{label}-{}", std::process::id());
    let (seed, seed_state) = pool.container();
    let first = lap_wired(&seed, &tag, (&pool.host, &seed_state), &["land", "verify"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let (two, two_state) = pool.container_as(how);
    let pulled = lap_wired(&two, &tag, (&pool.host, &two_state), &["receipt", "pull"]);
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    commit_file(&two, UNITS[1].file, "the target, unlapped\n");
    common::git_in(&two, &["checkout", "-q", "-b", "e3"]);
    commit_file(&two, UNITS[0].file, "changed on the branch\n");
    let from = ran(&pool.ledger, 0).len();
    let out = lap_wired(&two, &tag, (&pool.host, &two_state), &["land", "verify"]);
    let mut outcome = measure(&out, &pool.ledger, from);
    let mut ran_now = ran(&pool.ledger, from);
    ran_now.sort();
    if ran_now != [UNITS[0].step, UNITS[1].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// B6: a file one unit lists is deleted: that unit runs, nothing else.
fn case_b6(case: &Case) -> Outcome {
    with_unit(
        case,
        &LISTER,
        &[("k/one.txt", "one\n"), ("k/two.txt", "two\n")],
        |dir| {
            common::git_in(dir, &["rm", "-q", "k/one.txt"]);
            common::git_in(dir, &["commit", "-qm", "delete"]);
        },
    )
}

// B7: a file one unit lists is renamed, content unchanged: the path is part
// of the unit's identity, so that unit runs once.
fn case_b7(case: &Case) -> Outcome {
    with_unit(case, &LISTER, &[("k/one.txt", "one\n")], |dir| {
        common::git_in(dir, &["mv", "k/one.txt", "k/uno.txt"]);
        common::git_in(dir, &["commit", "-qm", "rename"]);
    })
}

// B20: `a.txt`'s mode bit flips, content unchanged: the unit reading it
// runs, as B3, and only it.
fn case_b20(case: &Case) -> Outcome {
    let mut outcome = after_change(case, |dir| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(dir.join("a.txt"), std::fs::Permissions::from_mode(0o755))
                .expect("chmod a.txt");
        }
        common::git_in(dir, &["update-index", "--chmod=+x", "a.txt"]);
        common::git_in(dir, &["commit", "-qm", "mode"]);
    });
    if outcome.counters.get("ran").map(String::as_str) != Some("1") {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C16: `f-a`'s inputs pattern widens; `f-a` alone runs, 0 elsewhere.
fn case_c16(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    let narrow = r#"inputs = ["a.txt"]"#;
    assert!(
        config.contains(narrow),
        "the fixture's `f-a` row declares a.txt"
    );
    let first = lap(&dir, "C16");
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(
        &dir,
        "batten.toml",
        &config.replacen(narrow, r#"inputs = ["a.txt", "c.txt"]"#, 1),
    );
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C16");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [UNITS[0].step] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

// C17: `f-b` loses its inputs, so it moves from receipted to unreceipted;
// it runs once, 0 elsewhere.
fn case_c17(case: &Case) -> Outcome {
    let (dir, ledger) = fixture(&own(case, ""));
    let config = std::fs::read_to_string(dir.join("batten.toml")).expect("the config");
    // AN UNRECEIPTED ROW DECLARES NEITHER `inputs` NOR `tools`: a row with
    // one alone is refused at load.
    // The `inputs` line and the whole `tools` line after it, whatever tools
    // the fixture declares (the env tool joined them, C6b).
    let start = "inputs = [\"b.txt\"]\ntools = ";
    let at = config
        .find(start)
        .expect("the fixture's `f-b` row declares b.txt");
    let end = at + start.len() + config[at + start.len()..].find('\n').expect("a tools line") + 1;
    let keyed = &config[at..end];
    let first = lap(&dir, "C17");
    assert!(first.status.success(), "{}", stderr(&first));
    commit_file(&dir, "batten.toml", &config.replacen(keyed, "", 1));
    let from = ran(&ledger, 0).len();
    let out = lap(&dir, "C17");
    let ran_now = ran(&ledger, from);
    let mut outcome = measure(&out, &ledger, from);
    if ran_now != [UNITS[1].step] {
        outcome.broken.insert(String::from("behaviour"));
        outcome.counters.insert(
            String::from("stages"),
            format!("{:?}", stage_verdicts(&out)),
        );
        outcome.counters.insert(
            String::from("exit"),
            format!(
                "{:?} {}",
                out.status.code(),
                stderr(&out)
                    .lines()
                    .find(|line| line.contains("deny") || line.contains("error"))
                    .unwrap_or("")
            ),
        );
        outcome.counters.insert(
            String::from("gate"),
            format!("{}\n{}", String::from_utf8_lossy(&out.stdout), stderr(&out))
                .lines()
                .filter(|line| !line.contains("step counters"))
                .map(|line| line.chars().take(240).collect::<String>())
                .collect::<Vec<_>>()
                .join(" | "),
        );
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), stderr(&out));
        if let Some(path) = text
            .lines()
            .find(|line| line.contains("gate log"))
            .and_then(|line| line.split("; read ").nth(1))
            .and_then(|rest| rest.split_whitespace().next())
        {
            outcome.counters.insert(
                String::from("gate_log"),
                std::fs::read_to_string(path).unwrap_or_else(|error| format!("{path}: {error}")),
            );
        }
    }
    outcome
}

/// Run the case `case` names, from `RUNS`; a case with no row is broken on
/// `scenario`, so a row deleted by mistake reads red, never green.
fn scenario(case: &Case) -> Outcome {
    RUNS.iter().find(|(id, _)| *id == case.id).map_or_else(
        || Outcome {
            counters: BTreeMap::new(),
            broken: [String::from("scenario")].into(),
        },
        |(_, run)| run(case),
    )
}

/// A case's own function.
type Run = fn(&Case) -> Outcome;

/// Declare every built case once: its test's name, its id, its function.
/// Expands to `RUNS`, which [`scenario`] reads, and one `#[test]` per case in
/// `case::`, so nextest runs each alone and in parallel and a changed case
/// reruns by itself (CLOUD-3043).
macro_rules! cases {
    (
        $($test:ident => $id:literal, $run:path;)*
        @traced $($traced_id:literal, $traced_run:path;)*
        @split $($split_id:literal, $split_run:path;)*
    ) => {
        /// One row per case: its id and its own function. An `@traced` row is
        /// judged here too, and its test lives in `receipt_conformance_traced`,
        /// a module the `test:traced` row names: its case spawns `step run`,
        /// which reaches a tracer, and this module must not.
        /// A `@split` row is judged in parts, one test per part, written
        /// beside its function (CLOUD-2904).
        const RUNS: &[(&str, Run)] = &[
            $(($id, $run),)* $(($traced_id, $traced_run),)* $(($split_id, $split_run),)*
        ];

        /// One test per built case, each judged alone.
        mod case {
            $(
                #[test]
                fn $test() {
                    super::judge_one($id);
                }
            )*
        }
    };
}

cases! {
    a0 => "A0", case_a0;
    a1 => "A1", case_a1;
    a2 => "A2", case_a2;
    a12 => "A12", case_a12;
    e6 => "E6", case_e6;
    e7 => "E7", case_e7;
    e8 => "E8", case_e8;
    e9 => "E9", case_e9;
    e10 => "E10", case_e10;
    v1 => "V1", case_v1;
    v2 => "V2", case_v2;
    v3 => "V3", case_v3;
    a6 => "A6", case_a6;
    a6b => "A6b", case_a6b;
    p8b => "P8b", case_p8b;
    n1 => "N1", case_n1;
    n2 => "N2", case_n2;
    n3 => "N3", case_n3;
    n4 => "N4", case_n4;
    p6 => "P6", case_p6;
    p1 => "P1", case_p1;
    p1b => "P1b", case_p1b;
    p2 => "P2", case_p2;
    p3 => "P3", case_p3;
    p10 => "P10", case_p10;
    p9 => "P9", case_p9;
    p7 => "P7", case_p7;
    p11 => "P11", case_p11;
    p8 => "P8", case_p8;
    a5 => "A5", case_a5;
    b1 => "B1", case_b1;
    b13 => "B13", case_b1;
    b2 => "B2", case_b2;
    b3 => "B3", case_b3;
    b8 => "B8", case_b8;
    c2 => "C2", case_c2;
    c4 => "C4", case_c4;
    c14 => "C14", case_c14;
    c15 => "C15", case_c15;
    c1 => "C1", case_c1;
    b18 => "B18", case_b18;
    a11 => "A11", case_a11;
    e5 => "E5", case_e5;
    g6 => "G6", case_g6;
    g7 => "G7", case_g7;
    r1 => "R1", case_r1;
    r2 => "R2", case_r2;
    r3 => "R3", case_r3;
    d1 => "D1", case_d1;
    d2 => "D2", case_d2;
    d10 => "D10", case_d10;
    d3b => "D3b", case_d3b;
    d5 => "D5", case_d5;
    d7 => "D7", case_d7;
    d8 => "D8", case_d8;
    c3 => "C3", case_c3;
    c6b => "C6b", case_c6b;
    c9 => "C9", case_c9;
    g9 => "G9", case_c9;
    a3 => "A3", case_a3;
    c11 => "C11", case_c11;
    c12 => "C12", case_c12;
    c12b => "C12b", case_c12b;
    c5 => "C5", case_c5;
    p1c => "P1c", case_p1c;
    e1 => "E1", case_e1;
    e2 => "E2", case_e2;
    e3 => "E3", case_e3;
    e4 => "E4", case_e4;
    x6 => "X6", case_x6;
    x6b => "X6b", case_x6b;
    x7 => "X7", case_x7;
    x7b => "X7b", case_x7b;
    x1 => "X1", case_x1;
    x2 => "X2", case_x2;
    x3 => "X3", case_x3;
    x4 => "X4", case_x4;
    c7 => "C7", case_c7;
    x10 => "X10", case_x10;
    x13 => "X13", case_x13;
    x15 => "X15", case_x15;
    x14 => "X14", case_x14;
    x12 => "X12", case_x12;
    c6 => "C6", case_c6;
    b16 => "B16", case_b16;
    b4 => "B4", case_b4;
    b5 => "B5", case_b5;
    b14 => "B14", case_b14;
    b9b => "B9b", case_b9b;
    b11 => "B11", case_b11;
    b12 => "B12", case_b12;
    b9 => "B9", case_b9;
    b21 => "B21", case_b21;
    b22 => "B22", case_b22;
    t1 => "T1", case_t1;
    x11 => "X11", case_x11;
    r4 => "R4", case_x11;
    x5 => "X5", case_x5;
    t2 => "T2", case_t2;
    t3 => "T3", case_t2;
    t4 => "T4", case_t4;
    t5 => "T5", case_t5;
    t7 => "T7", case_t7;
    t8 => "T8", case_t8;
    t6 => "T6", case_t6;
    d3 => "D3", case_d3;
    d4 => "D4", case_d3;
    a7 => "A7", case_a7;
    f1 => "F1", case_f1;
    f2 => "F2", case_f2;
    f4 => "F4", case_f4;
    f5 => "F5", case_f5;
    p5 => "P5", case_p5;
    a3b => "A3b", case_a3b;
    b19 => "B19", case_b19;
    c8 => "C8", case_c8;
    c13 => "C13", case_c13;
    a4 => "A4", case_a4;
    d12 => "D12", case_d12;
    d9 => "D9", case_d9;
    d13 => "D13", case_d13;
    d6 => "D6", case_d6;
    d11 => "D11", case_d11;
    a10 => "A10", case_a10;
    g8 => "G8", case_g8;
    a9 => "A9", case_a9;
    a8 => "A8", case_a8;
    a0b => "A0b", case_a0b;
    a9b => "A9b", case_a9b;
    c10 => "C10", case_c10;
    b15 => "B15", case_b15;
    d14 => "D14", case_d14;
    b6 => "B6", case_b6;
    b7 => "B7", case_b7;
    b20 => "B20", case_b20;
    c16 => "C16", case_c16;
    c17 => "C17", case_c17;
    g4 => "G4", case_g4;
    @traced
    "T9", case_t9;
    "B10", case_b10;
    "F3", case_f3;
    "F6", case_f6;
    "F7", case_f7;
    "G5", case_g5;
    "G1", case_g1;
    "G2", case_g2;
    "G3", case_g3;
    "B17", case_b17;
    @split
    "E11", case_e11;
    "X9", case_x9;
    "X8", case_x8;
    "P4", case_p4;
}

/// P4's two halves, each judged as the whole case is (CLOUD-2904).
mod case_p4 {
    use super::{judge_run, scenario_p4};

    #[test]
    fn to_a_new_store() {
        judge_run("P4", |_| scenario_p4(false));
    }

    #[test]
    fn to_an_existing_store() {
        judge_run("P4", |_| scenario_p4(true));
    }
}

/// X8 at each stop point, judged as the whole case is (CLOUD-2904).
mod case_x8 {
    use super::{judge_run, stopped_publish, stopped_retention};

    #[test]
    fn k14_retention() {
        judge_run("X8", stopped_retention);
    }

    #[test]
    fn k15_publish() {
        judge_run("X8", stopped_publish);
    }
}

/// X9 at each stop point, judged as the whole case is (CLOUD-2904).
mod case_x9 {
    use super::{X9_KINDS, judge_run, leftovers_cleared};

    #[test]
    fn k16() {
        judge_run("X9", |case| leftovers_cleared(case, &X9_KINDS[0..1]));
    }

    #[test]
    fn k17() {
        judge_run("X9", |case| leftovers_cleared(case, &X9_KINDS[1..2]));
    }

    #[test]
    fn k18() {
        judge_run("X9", |case| leftovers_cleared(case, &X9_KINDS[2..3]));
    }

    #[test]
    fn k24() {
        judge_run("X9", |case| leftovers_cleared(case, &X9_KINDS[3..4]));
    }
}

/// E11 in its parts, each judged as the whole case is (CLOUD-2904).
mod case_e11 {
    use super::{E11, judge_run, partial_clones_part};

    #[test]
    fn e1_unchanged() {
        judge_run("E11", |case| {
            partial_clones_part(case, E11::OffTarget(false))
        });
    }

    #[test]
    fn e2_changed() {
        judge_run("E11", |case| {
            partial_clones_part(case, E11::OffTarget(true))
        });
    }

    #[test]
    fn a2_and_f5_pulled() {
        judge_run("E11", |case| partial_clones_part(case, E11::Pulled));
    }

    #[test]
    fn d4_rebased() {
        judge_run("E11", |case| partial_clones_part(case, E11::Rebased));
    }

    #[test]
    fn e3_moved() {
        judge_run("E11", |case| partial_clones_part(case, E11::Moved));
    }
}

/// The cases that do not hold yet: no function measures them, or one does and
/// they fail beyond what they are owed for. A listed case's test asserts it is
/// still red, so one that starts holding is earned by deleting it here, as an
/// owed line is (CLOUD-3043). [`every_case_is_built_or_listed_unbuilt`] holds
/// the lists to `cases.toml`.
const UNBUILT: &[&str] = &[];

/// The toy crate G1–G3 sweep: two functions, one test each, no dependencies,
/// so a cold test build costs ~0.15 s (measured on CLOUD-3043). Edition 2024:
/// the schema's probe prelude uses `let` chains.
const TOY_LIB: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n\n\
                       pub fn neg(a: bool) -> bool {\n    !a\n}\n";

/// The toy crate's tests: one per function, each catching that function's
/// mutants and no other's.
const TOY_TESTS: &str = "use toy::{add, neg};\n\n#[test]\nfn adds() {\n    \
                         assert_eq!(add(2, 3), 5);\n}\n\n#[test]\nfn negates() {\n    \
                         assert!(neg(false));\n    assert!(!neg(true));\n}\n";

/// The toy crate at `dir`, committed with this repository's own
/// `cargo-mutants` provision row, its base commit returned.
/// This repository's own `cargo-mutants` `[[provision]]` row, its platform
/// tables only, for a fixture whose step reaches the mutation tooling (the
/// toy crate's sweeps; F3's reach seed).
pub(crate) fn mutants_provision() -> String {
    let ours = common::committed_config();
    let row = ours
        .split("\n[[provision]]\n")
        .find(|row| row.starts_with("name = \"cargo-mutants\""))
        .expect("this repository provisions cargo-mutants");
    let linux = row
        .split("\n\n")
        .filter(|part| part.starts_with("name") || part.starts_with("[provision.platforms."))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("[[provision]]\n{linux}\n\n")
}

fn toy_crate(dir: &Path) -> String {
    common::init_repo(dir);
    common::write(
        dir,
        "Cargo.toml",
        "[package]\nname = \"toy\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    );
    common::write(dir, "src/lib.rs", TOY_LIB);
    common::write(dir, "tests/t.rs", TOY_TESTS);
    common::write(dir, ".gitignore", "target\n");
    common::write(
        dir,
        "batten.toml",
        &format!("version = 1\n\n{}", mutants_provision()),
    );
    common::git_in(dir, &["add", "-A"]);
    common::git_in(dir, &["commit", "-qm", "the toy crate"]);
    common::git_in(dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// G1: the text of one function changes (`add`); the sweep judges that
/// function's mutants and no other's (`neg`'s), and catches them.
fn case_g1(case: &Case) -> Outcome {
    let dir = common::scratch(&own(case, "")).join("toy");
    let base = toy_crate(&dir);
    common::write(&dir, "src/lib.rs", &TOY_LIB.replace("a + b", "b + a"));
    common::git_in(&dir, &["commit", "-qam", "add's text"]);
    let out = crate::receipt_conformance_traced::toy_sweep(&dir, &base);
    let said = format!("{}{}", stdout(&out), stderr(&out));
    let mut broken = BTreeSet::new();
    if !out.status.success()
        || !said.contains("judging 4 mutant(s)")
        || said.contains("neg ->")
        || !said.contains("{\"caught\": 4}")
    {
        broken.insert(String::from("behaviour"));
    }
    Outcome {
        counters: BTreeMap::new(),
        broken,
    }
}

/// G2: a test that reaches `m = 1` function (`adds`, which reaches `add`)
/// changes; the sweep re-judges that function's mutants and no other's. A
/// first sweep over both functions records every verdict and each mutant's
/// reaching cases; after `adds` alone changes, `add`'s four mutants run again
/// and `neg`'s three are reused.
fn case_g2(case: &Case) -> Outcome {
    let dir = common::scratch(&own(case, "")).join("toy");
    let base = toy_crate(&dir);
    let both = TOY_LIB.replace("a + b", "b + a").replace("!a", "!(a)");
    common::write(&dir, "src/lib.rs", &both);
    common::git_in(&dir, &["commit", "-qam", "both functions' text"]);
    let first = crate::receipt_conformance_traced::toy_sweep(&dir, &base);
    assert!(first.status.success(), "{}", stderr(&first));
    let recorded = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    common::write(
        &dir,
        "tests/t.rs",
        &TOY_TESTS.replace("add(2, 3), 5", "add(3, 4), 7"),
    );
    common::git_in(&dir, &["commit", "-qam", "adds' text"]);
    let out = crate::receipt_conformance_traced::toy_sweep(&dir, &recorded);
    let said = format!("{}{}", stdout(&out), stderr(&out));
    let mut broken = BTreeSet::new();
    if !out.status.success() || !said.contains("3 reused, 4 ran") {
        broken.insert(String::from("behaviour"));
    }
    Outcome {
        counters: BTreeMap::new(),
        broken,
    }
}
/// The `reused, ran` counts a sweep's summary line gives (`… : R reused, N ran`).
fn sweep_counts(said: &str) -> Option<(u64, u64)> {
    let line = said
        .lines()
        .rev()
        .find(|line| line.contains(" reused, ") && line.ends_with(" ran"))?;
    let (_, tail) = line.rsplit_once(": ")?;
    let (reused, ran) = tail.split_once(" reused, ")?;
    Some((
        reused.trim().parse().ok()?,
        ran.trim_end_matches(" ran").trim().parse().ok()?,
    ))
}

/// B17: a new test reaching `add` (`T`, `M`). The sweep over it re-judges
/// `add`'s mutants, reusing the rest (G2's `3 reused, 4 ran`); and a sweep
/// killed after it starts judging, swept again, still judges every mutant
/// `add`'s change reaches: the two together account for all seven.
fn case_b17(case: &Case) -> Outcome {
    let mut broken = BTreeSet::new();
    let mut counters = BTreeMap::new();
    let added = |dir: &Path| {
        common::write(
            dir,
            "tests/u.rs",
            "use toy::add;\n\n#[test]\nfn adds_again() {\n    assert_eq!(add(1, 1), 2);\n}\n",
        );
        common::git_in(dir, &["add", "-A"]);
        common::git_in(dir, &["commit", "-qm", "a new test reaching add"]);
    };
    // UNINTERRUPTED: the new test's sweep.
    let dir = common::scratch(&own(case, "")).join("toy");
    let base = toy_crate(&dir);
    let first = crate::receipt_conformance_traced::toy_sweep(&dir, &base);
    assert!(first.status.success(), "{}", stderr(&first));
    let recorded = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    added(&dir);
    let out = crate::receipt_conformance_traced::toy_sweep(&dir, &recorded);
    let said = format!("{}{}", stdout(&out), stderr(&out));
    let counts = sweep_counts(&said);
    counters.insert(String::from("sweep"), format!("{counts:?}"));
    // THE CASE STATES "`f`'s MUTANTS RUN", not that the others are reused:
    // `add`'s four must be among those run (ruled 7 Dec, lander).
    if !out.status.success() || counts.is_none_or(|(_, ran)| ran < 4) {
        broken.insert(String::from("behaviour"));
    }
    // KILLED BETWEEN: the same change, its sweep killed once judging starts,
    // then swept again.
    let dir = common::scratch(&own(case, "-killed")).join("toy");
    let base = toy_crate(&dir);
    let first = crate::receipt_conformance_traced::toy_sweep(&dir, &base);
    assert!(first.status.success(), "{}", stderr(&first));
    let recorded = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    added(&dir);
    // BETWEEN THE TWO STEPS (ruled 7 Dec, lander): the test step runs the new
    // test and the lap dies before the mutation step starts; the next lap's
    // sweep must still judge `add`'s mutants, not read the test's pass as the
    // change already swept.
    #[expect(
        clippy::disallowed_types,
        reason = "stays: B17's test step, the toy crate's own `cargo test` run as the lap's test row would, its output only asserted green"
    )]
    let tested = std::process::Command::new("cargo")
        .args(["test", "--quiet"])
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .streamed_output()
        .expect("run the test step");
    assert!(tested.status.success(), "{}", stderr(&tested));
    let again = crate::receipt_conformance_traced::toy_sweep(&dir, &recorded);
    let said = format!("{}{}", stdout(&again), stderr(&again));
    let counts = sweep_counts(&said);
    counters.insert(String::from("after_kill"), format!("{counts:?}"));
    if !again.status.success() || counts.is_none_or(|(_, ran)| ran < 4) {
        broken.insert(String::from("behaviour"));
        let tail: Vec<&str> = said.lines().rev().take(8).collect();
        counters.insert(String::from("after_kill_tail"), tail.join(" | "));
    }
    Outcome { counters, broken }
}

/// G4: `n = 2` new commits on a branch whose first three hold receipts. The
/// commit check judges the two (`ran=2`) and reads only those two
/// (`commits_visited=2`): the receipted prefix is counted, never walked.
fn case_g4(case: &Case) -> Outcome {
    let dir = common::scratch_repo(&own(case, "repo"));
    common::git_in(&dir, &["config", "user.name", "Accountable Human"]);
    common::git_in(&dir, &["config", "user.email", "human@example.test"]);
    common::write(
        &dir,
        "batten.toml",
        "version = 1\n\n[commit]\nsubject_pattern = \"^(feat|chore): .+\"\n",
    );
    let commit = |file: &str, subject: &str| {
        common::write(&dir, file, subject);
        common::git_in(&dir, &["add", "-A"]);
        common::git_in(&dir, &["commit", "-q", "-m", subject]);
    };
    commit("base.txt", "chore: base");
    let base = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let check = || {
        common::batten()
            .current_dir(&dir)
            .args(["commit", "check", &format!("{base}..HEAD")])
            .output()
            .expect("run batten")
    };
    for (file, subject) in [("a", "feat: one"), ("b", "feat: two"), ("c", "feat: three")] {
        commit(file, subject);
    }
    let first = check();
    assert!(first.status.success(), "{}", stderr(&first));
    commit("d", "feat: four");
    commit("e", "feat: five");
    let out = check();
    let said = stderr(&out);
    let judged = said
        .split("commit check: judged ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("?")
        .to_owned();
    let mut counters = engine_counters(&out);
    counters.insert(String::from("ran"), judged);
    let mut broken = BTreeSet::new();
    if !out.status.success() {
        broken.insert(String::from("behaviour"));
    }
    Outcome { counters, broken }
}
/// G3: the branch differs from the target in both functions, and the last
/// passing run's record is one change ago. The sweep reads the change from
/// that record, not from the target: only `neg`'s three mutants are keyed,
/// and its counters say `diff_base=record keys=3`.
fn case_g3(case: &Case) -> Outcome {
    let dir = common::scratch(&own(case, "")).join("toy");
    let base = toy_crate(&dir);
    common::write(&dir, "src/lib.rs", &TOY_LIB.replace("a + b", "b + a"));
    common::git_in(&dir, &["commit", "-qam", "add's text"]);
    let first = crate::receipt_conformance_traced::toy_sweep(&dir, &base);
    assert!(first.status.success(), "{}", stderr(&first));
    common::write(
        &dir,
        "src/lib.rs",
        &TOY_LIB.replace("a + b", "b + a").replace("!a", "!(a)"),
    );
    common::git_in(&dir, &["commit", "-qam", "neg's text"]);
    let out = crate::receipt_conformance_traced::toy_sweep(&dir, &base);
    let mut broken = BTreeSet::new();
    if !out.status.success() {
        broken.insert(String::from("behaviour"));
    }
    Outcome {
        counters: engine_counters(&out),
        broken,
    }
}

/// A step a git hook runs never waits on the shared store (8 Dec).
///
/// The first `pre-push` after a commit took 62.4 s, 58 s of it after its
/// steps had answered: the minted receipts' export (`join_if_written`) and a
/// miss's refresh each waited on the state host over the network. Here the
/// host never answers, and the step must still exit at once with its verdict.
///
/// Fails by: a step outside a lap joining the drainer, or refreshing the
/// store before it runs, so the hook waits on a host that never answers.
#[test]
fn a_step_outside_a_lap_never_waits_on_the_state_store() {
    use crate::common::state_host::{Fault, https_host};
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = "hook-never-waits";
    let host = https_host(
        name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_repo(name)),
        ],
    );
    let one = wired_clone(name, &host);
    units_into(&one, &one.with_file_name(format!("ledger-{name}")));
    for _ in 0..64 {
        host.fault_on("git-receive-pack", Fault::NeverAnswer);
        host.fault_on("git-upload-pack", Fault::NeverAnswer);
    }
    let state = common::scratch(&format!("{name}-state")).join("state");
    let mut command = lap_wired_command(&one, name, (&host, &state), &["step", "run", "f-a"], &[]);
    command.env_remove(batten::land::LAP_PID);
    // Waits on the step's own exit: a step that waited on a host that never
    // answers would hang here, and nextest's per-case limit cuts it.
    let out = command.streamed_output().expect("run batten");
    assert!(out.status.success(), "{}", stderr(&out));
}

/// A receipt pull fetches every moved slot in one request (8 Dec).
///
/// A pull fetched the store's slots one by one, an advertisement and a
/// request each: up to 33 round trips, so a lap's start spent minutes on
/// `read receipts`. A fresh container pulling a store the first container
/// laps into makes one advertisement per ref it reads (three) and one
/// upload-pack request each, plus one only for a blob gap.
///
/// Fails by: a request per slot, or an advertisement per slot.
#[test]
fn a_pull_fetches_every_moved_slot_in_one_request() {
    let pool = Pool::new("pull-one-request");
    let tag = format!("pull-one-{}", std::process::id());
    let (first, first_state) = pool.container();
    let minted = lap_wired(
        &first,
        &tag,
        (&pool.host, &first_state),
        &["land", "verify"],
    );
    assert!(minted.status.success(), "{}", stderr(&minted));
    let state = crate::receipt_publish::STATE_PATH;
    let count = |host: &crate::common::state_host::Host, suffix: &str| {
        host.requests()
            .iter()
            .filter(|target| target.contains(state) && target.ends_with(suffix))
            .count()
    };
    let (posts, ads) = (
        count(&pool.host, "/git-upload-pack"),
        count(&pool.host, "service=git-upload-pack"),
    );
    let (second, second_state) = pool.container();
    let pulled = lap_wired(
        &second,
        &tag,
        (&pool.host, &second_state),
        &["receipt", "pull"],
    );
    assert!(pulled.status.success(), "{}", stderr(&pulled));
    let made = count(&pool.host, "/git-upload-pack") - posts;
    let advertised = count(&pool.host, "service=git-upload-pack") - ads;
    assert!(made >= 1, "the pull fetched the minted slots");
    // THREE REFS A PULL READS: the branch's receipts, the shared mutate ref,
    // and the row store's slots, which are one request however many moved,
    // plus one more for a blob gap.
    assert!(
        made <= 4,
        "{made} upload-pack requests: the slots must share one"
    );
    assert!(
        advertised <= 3,
        "{advertised} advertisements: one per ref, never per slot"
    );
}

// --- the four promises against bare nextest (CLOUD-2904) -------------------

/// The units each promise case's journaled step holds: enough that a wrapper
/// per case or a started held case shows as a count, few enough to build cold.
const PROMISE_UNITS: usize = 30;

/// Entries under every directory named `name` below `dir`: a run state's
/// tally of wrapper processes (`spawned`, `replayed`), cleared by each run.
fn tally_under(dir: &Path, name: &str) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .map(|path| {
            if path.file_name().is_some_and(|file| file == name) {
                std::fs::read_dir(&path).map_or(0, Iterator::count)
            } else {
                tally_under(&path, name)
            }
        })
        .sum()
}

/// The wrapper processes the last run under `state` started: each case it
/// ran (`spawned`) or answered from a pass (`replayed`).
fn wrapped_under(state: &Path) -> usize {
    tally_under(state, "spawned") + tally_under(state, "replayed")
}

/// The cases nextest started in the last journaled run under `state`: its
/// `JUnit` report's testcases. A run that never started leaves none, as the
/// report is removed before each measured lap.
fn started_under(state: &Path) -> usize {
    find_file(state, "journal-junit.xml")
        .and_then(|report| std::fs::read_to_string(report).ok())
        .map_or(0, |xml| xml.matches("<testcase ").count())
}

/// Remove the journaled run's report and wrapper tallies under `state`, so a
/// lap that never starts nextest reads `started=0` and `wrapped=0` rather
/// than the last run's.
fn forget_report(state: &Path) {
    if let Some(report) = find_file(state, "journal-junit.xml") {
        let _ = std::fs::remove_file(report);
    }
    clear_tallies(state);
}

/// Remove every wrapper tally directory below `dir` ([`wrapped_under`]).
fn clear_tallies(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if !path.is_dir() {
            continue;
        }
        if path
            .file_name()
            .is_some_and(|file| file == "spawned" || file == "replayed")
        {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            clear_tallies(&path);
        }
    }
}

/// Bare `cargo nextest run` over the fixture at `dir`, as the step runs it
/// with no journal: how many cases it ran, by `ledger`.
fn bare_ran(dir: &Path, ledger: &Path) -> usize {
    let bare = ledger.with_extension("bare");
    #[expect(
        clippy::disallowed_types,
        reason = "stays, and test-only: the bare arm is cargo nextest run with no journal, which no common helper makes"
    )]
    let status = std::process::Command::new("cargo")
        .current_dir(dir)
        // The outer run's profile names one this fixture does not declare.
        .env_remove("NEXTEST_PROFILE")
        .env("CONFORMANCE_LEDGER", &bare)
        .env("CARGO_TARGET_DIR", dir.with_file_name("units-target"))
        .args([
            "nextest",
            "run",
            "--manifest-path",
            "units/Cargo.toml",
            "--no-tests=fail",
        ])
        .streamed_output()
        .expect("run bare nextest");
    assert!(status.status.success(), "{}", stderr(&status));
    std::fs::read_to_string(bare).map_or(0, |text| text.lines().count())
}

/// A wired journaled fixture of [`PROMISE_UNITS`] units for `case`: its
/// clone, ledger, host and state.
fn promise_fixture(
    case: &Case,
) -> (
    PathBuf,
    PathBuf,
    crate::common::state_host::Host,
    PathBuf,
    PathBuf,
) {
    use crate::common::state_host::https_host;
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = own(case, "");
    let state_git = state_repo(&name);
    let host = https_host(
        &name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_git.clone()),
        ],
    );
    let dir = wired_clone(&name, &host);
    let ledger = dir.with_file_name(format!("ledger-{}", case.id));
    journaled_into(&dir, &ledger, PROMISE_UNITS);
    let state = common::scratch(&format!("{name}-state")).join("state");
    (dir, ledger, host, state, state_git)
}

/// One measured `land verify` over the promise fixture: `ran` from the
/// ledger, `started` and `wrapped` from the run state, and `excess`, the
/// cases started beyond `owed`, what bare nextest filtered to the cases with
/// no receipt would start.
fn promise_lap(
    (dir, ledger, host, state): (&Path, &Path, &crate::common::state_host::Host, &Path),
    id: &str,
    owed: usize,
    envs: &[(&str, &str)],
) -> Outcome {
    forget_report(state);
    let from = ran(ledger, 0).len();
    let mut vars = vec![(batten::mutate::resume::SEED_ENV, "1")];
    vars.extend_from_slice(envs);
    let out = lap_wired_env(dir, id, (host, state), &["land", "verify"], &vars);
    let started = started_under(state);
    let mut outcome = measured(&[]);
    for (name, value) in [
        ("ran", ran(ledger, from).len()),
        ("started", started),
        ("wrapped", wrapped_under(state)),
        ("excess", started.saturating_sub(owed)),
        ("owed", owed),
    ] {
        outcome.counters.insert(name.to_owned(), value.to_string());
    }
    if !out.status.success() {
        outcome.broken.insert(String::from("lap"));
        outcome
            .counters
            .insert(String::from("lap_stderr"), stderr(&out));
    }
    outcome
}

/// N1, promise 1: a fresh lap with zero receipts against bare nextest on the
/// same fixture: it runs what bare runs and starts no wrapper.
fn case_n1(case: &Case) -> Outcome {
    let (dir, ledger, host, state, _) = promise_fixture(case);
    let bare = bare_ran(&dir, &ledger);
    let mut outcome = promise_lap((&dir, &ledger, &host, &state), &case.id, bare, &[]);
    outcome
        .counters
        .insert(String::from("bare_ran"), bare.to_string());
    if outcome.counters.get("ran") != Some(&bare.to_string()) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// N2, promise 2: a lap over a seeded base with every unit's file changed is
/// killed with the last unit by name held open; the same container laps
/// again. Every case the killed lap passed is held: never started, so the
/// rerun starts what bare filtered to the unreceipted cases starts.
#[cfg(target_os = "linux")]
fn case_n2(case: &Case) -> Outcome {
    use std::os::unix::process::CommandExt as _;
    let (dir, ledger, host, state, _) = promise_fixture(case);
    seeded_base(&dir, &case.id, (&host, &state));
    for unit in 0..PROMISE_UNITS {
        common::write(
            &dir,
            &format!("units/u/{unit}.txt"),
            &format!("{unit} again\n"),
        );
    }
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-qm", "every unit's file"]);
    // `u9` IS LAST BY NAME of `u0` … `u29`, run serially.
    let last = "9";
    let fifos = common::scratch(&format!("{}-fifos", own(case, "")));
    let (report, go) = (fifos.join("report"), fifos.join("go"));
    common::fifo(&report);
    common::fifo(&go);
    let (report_at, go_at) = (report.display().to_string(), go.display().to_string());
    let record = fifos.join("lap.stderr");
    let from = ran(&ledger, 0).len();
    let mut command = lap_wired_command(
        &dir,
        &case.id,
        (&host, &state),
        &["land", "verify"],
        &[
            (batten::mutate::resume::SEED_ENV, "1"),
            ("NEXTEST_TEST_THREADS", "1"),
            ("CONFORMANCE_HOLD_UNIT", last),
            ("CONFORMANCE_REPORT", &report_at),
            ("CONFORMANCE_GO", &go_at),
        ],
    );
    command
        .process_group(0)
        .stderr(std::fs::File::create(&record).expect("create the lap record"));
    let pid = held_or_ended(command.spawn().expect("start the lap"), &report, &record);
    kill_group(pid);
    let passed = ran(&ledger, from).len();
    let pending = tally_under(&state, "pending");
    let owed = PROMISE_UNITS - passed;
    let mut outcome = promise_lap((&dir, &ledger, &host, &state), &case.id, owed, &[]);
    outcome
        .counters
        .insert(String::from("killed_passed"), passed.to_string());
    outcome
        .counters
        .insert(String::from("killed_pending"), pending.to_string());
    if outcome.counters.get("ran") != Some(&owed.to_string()) {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`case_n2`] off its platform: its subject is a killed unix process group.
#[cfg(not(target_os = "linux"))]
fn case_n2(_: &Case) -> Outcome {
    unreachable!("case_n2 holds a linux process boundary")
}

/// N3, promise 3: a completed lap rerun with nothing changed skips the whole
/// run: no case started, no wrapper.
#[cfg(target_os = "linux")]
fn case_n3(case: &Case) -> Outcome {
    let (dir, ledger, host, state, _) = promise_fixture(case);
    seeded_base(&dir, &case.id, (&host, &state));
    let first = promise_lap((&dir, &ledger, &host, &state), &case.id, 0, &[]);
    let mut outcome = promise_lap((&dir, &ledger, &host, &state), &case.id, 0, &[]);
    outcome.counters.insert(
        String::from("first_started"),
        first.counters.get("started").cloned().unwrap_or_default(),
    );
    outcome
}

/// N4, promise 4: a second commit changing one unit's file reruns that unit
/// alone: every case that cannot have changed is held, never started.
#[cfg(target_os = "linux")]
fn case_n4(case: &Case) -> Outcome {
    let (dir, ledger, host, state, _) = promise_fixture(case);
    seeded_base(&dir, &case.id, (&host, &state));
    commit_file(&dir, "units/u/0.txt", "changed\n");
    let mut outcome = promise_lap((&dir, &ledger, &host, &state), &case.id, 1, &[]);
    let units = ran(
        &ledger,
        ran(&ledger, 0).len() - outcome.counters["ran"].parse::<usize>().unwrap_or(0),
    );
    outcome
        .counters
        .insert(String::from("units"), units.join(","));
    if units != ["u0"] {
        outcome.broken.insert(String::from("behaviour"));
    }
    outcome
}

/// [`case_n3`] off linux, where its seeded base is not built.
#[cfg(not(target_os = "linux"))]
fn case_n3(_: &Case) -> Outcome {
    unreachable!("case_n3 needs a seeded base, built on linux")
}

/// [`case_n4`] off linux, where its seeded base is not built.
#[cfg(not(target_os = "linux"))]
fn case_n4(_: &Case) -> Outcome {
    unreachable!("case_n4 needs a seeded base, built on linux")
}
