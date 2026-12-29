//! The binary-spawn ratchet (CLOUD-2904).
//!
//! The testing trophy here is integration IN-PROCESS: a case calls the
//! library's public interface over a fixture tree. Spawning the compiled
//! `batten` is legitimate only where the subject IS the process boundary —
//! argv parsing, exit codes, signal handling, stdout framing. Every other spawn
//! is a defect waiting to be moved in-process.
//!
//! So every call to a spawning helper (`common::batten`, `common::batten_as`)
//! is counted. A call whose subject is the boundary carries the marker
//! [`MARKER`] on the line directly above it, with a reason after it; every
//! other call counts against [`BASELINE`], a committed number that may only go
//! DOWN. Adding an unannotated spawn turns this red; moving one in-process and
//! lowering the number keeps it green; lowering the number without moving one
//! turns it red too, so the count cannot be wrong in either direction.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::at_root;

use std::fs;
use std::path::Path;

/// The committed ceiling on unannotated spawning call sites.
const BASELINE: &str = "bench/suites/SPAWNS";

/// The annotation a process-boundary spawn carries on the line above it.
const MARKER: &str = "// PROCESS-BOUNDARY:";

/// The helpers that start the compiled binary. `batten()` is no longer one: it
/// runs the library in process (CLOUD-2904).
const SPAWNERS: &[&str] = &["spawned_batten(", "batten_as("];

/// `(unannotated, annotated-without-reason)` call sites in `source`.
///
/// ONE PASS PER PATTERN OVER THE WHOLE TEXT (CLOUD-2904's trophy). The suite is
/// 11.7 MB of source; walking it line by line put this case past 10 ms in the
/// unoptimized test build. Only a hit pays for finding its own line and the
/// line above it.
fn census(source: &str) -> (usize, usize) {
    // The dependency's search runs at opt-level 2 (`[profile.dev.package."*"]`);
    // this crate's own code does not, which is where the time went.
    static CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| pattern(SPAWNERS));
    census_of(&CALL, source)
}

/// One alternation over `calls`, each matched literally.
fn pattern(calls: &[&str]) -> regex::Regex {
    let alternatives: Vec<String> = calls.iter().map(|s| regex::escape(s)).collect();
    regex::Regex::new(&alternatives.join("|")).expect("the spawner pattern compiles")
}

/// [`census`] over the call sites `call` matches.
fn census_of(call: &regex::Regex, source: &str) -> (usize, usize) {
    let (mut bare, mut reasonless) = (0, 0);
    {
        for hit in call.find_iter(source) {
            let at = hit.start();
            let line_start = source[..at].rfind('\n').map_or(0, |n| n + 1);
            let before = &source[line_start..at];
            let code = before.trim_start();
            // a comment, a definition, or a longer identifier is not a call
            if code.starts_with("//")
                || before.ends_with("fn ")
                || before
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            {
                continue;
            }
            let mut above_start = line_start;
            let mut above = line_above(source, above_start);
            // AN ARGUMENT ON ITS OWN LINE IS MARKED ABOVE ITS CALL (17 Dec):
            // rustfmt puts `common::spawned_batten(),` under `let held =
            // lap_held_through(`, so the line directly above is the call's
            // opener, and the mark sits over that.
            // The call opens its line once its own path (`common::`,
            // `crate::common::`) is set aside.
            let opens_line = code
                .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == ':')
                .is_empty();
            // THE OPENER OF THE CALL OR OF THE CLOSURE IT SITS IN (`(`, `{`):
            // the mark is over the statement, one line further up.
            if opens_line && (above.ends_with('(') || above.ends_with('{')) {
                above_start = source[..line_start.saturating_sub(1)]
                    .rfind('\n')
                    .map_or(0, |n| n + 1);
                above = line_above(source, above_start);
            }
            // A REASON WRAPPED OVER SEVERAL COMMENT LINES: the mark opens the
            // comment block that ends directly above the statement.
            while above.starts_with("//") && !above.starts_with(MARKER) && above_start > 0 {
                above_start = source[..above_start.saturating_sub(1)]
                    .rfind('\n')
                    .map_or(0, |n| n + 1);
                let next = line_above(source, above_start);
                if !next.starts_with("//") {
                    break;
                }
                above = next;
            }
            match above.strip_prefix(MARKER) {
                Some(reason) if reason.trim().is_empty() => reasonless += 1,
                Some(_) => {}
                None => bare += 1,
            }
        }
    }
    (bare, reasonless)
}

/// The trimmed line before the one starting at `line_start`, empty at the top.
fn line_above(source: &str, line_start: usize) -> &str {
    if line_start == 0 {
        return "";
    }
    source[..line_start - 1]
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .trim()
}

/// The committed ceiling on MARKED spawn sites (17 Dec): a new
/// `PROCESS-BOUNDARY` mark is a rise like an unmarked spawn, so a spawn can
/// leave the count only by moving in process, never by being marked.
const BOUNDARIES: &str = "bench/suites/BOUNDARIES";

/// The marked call sites in `source`: those [`census`] exempts, counted as the
/// bare sites the same source has with every mark neutralised, less the bare
/// and reasonless sites it has as written.
fn marked(source: &str) -> (usize, usize) {
    let (bare, reasonless) = census(source);
    let (stripped, _) = census(&source.replace(MARKER, "// UNMARKED:"));
    (stripped - bare - reasonless, 0)
}

fn tree_census(dir: &Path) -> (usize, usize) {
    tree_census_with(dir, &census)
}

/// [`tree_census`] with `count` judging each file.
fn tree_census_with(dir: &Path, count: &dyn Fn(&str) -> (usize, usize)) -> (usize, usize) {
    let mut total = (0, 0);
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let (b, r) = if path.is_dir() {
            tree_census_with(&path, count)
        } else if path.extension().is_some_and(|e| e == "rs")
            // THIS FILE NAMES THE PATTERNS IT COUNTS, as data, never as calls.
            && path.file_name().is_none_or(|name| name != "binary_spawn_ratchet.rs")
        {
            count(&batten::fsio::stream::source_text(&path).unwrap())
        } else {
            continue;
        };
        total = (total.0 + b, total.1 + r);
    }
    total
}

#[test]
fn an_unannotated_binary_spawn_is_counted_and_a_boundary_one_is_not() {
    let (bare, _) = census("let out = common::spawned_batten().arg(\"x\");\n");
    assert_eq!(bare, 1, "an unannotated spawn counts");
    let (bare, _) = census("let out = common::batten().arg(\"x\");\n");
    assert_eq!(bare, 0, "the in-process door is no spawn");
    let (bare, reasonless) =
        census("// PROCESS-BOUNDARY: exit code contract\nlet out = batten_as(p);\n");
    assert_eq!(
        (bare, reasonless),
        (0, 0),
        "a reasoned boundary spawn is exempt"
    );
    let (_, reasonless) = census("// PROCESS-BOUNDARY:\nlet out = spawned_batten();\n");
    assert_eq!(reasonless, 1, "a marker with no reason exempts nothing");
    let (bare, _) =
        census("pub(crate) fn spawned_batten() -> Batten {\n// common::spawned_batten()\n");
    assert_eq!(bare, 0, "definitions and comments are not call sites");
    let (bare, _) = census(
        "// PROCESS-BOUNDARY: a held lap\nlet held = lap_held_through(\n    common::spawned_batten(),\n    &dir,\n);\n",
    );
    assert_eq!(bare, 0, "an argument line is marked above its call");
    let (bare, _) =
        census("let held = lap_held_through(\n    common::spawned_batten(),\n    &dir,\n);\n");
    assert_eq!(bare, 1, "an unmarked argument line still counts");
    let (bare, _) = census(
        "// PROCESS-BOUNDARY: a held lap\nlet x = 1;\nlet held = f(common::spawned_batten());\n",
    );
    assert_eq!(bare, 1, "a mark two statements up exempts nothing");
    let (bare, _) = census(
        "// PROCESS-BOUNDARY: a reason that\n// wraps a line\nlet held = f(common::spawned_batten());\n",
    );
    assert_eq!(bare, 0, "a wrapped reason's mark opens its comment block");
    let (bare, _) = census(
        "// PROCESS-BOUNDARY: a held lap\nlet x = 1;\n// a plain note\nlet held = f(common::spawned_batten());\n",
    );
    assert_eq!(bare, 1, "a plain comment block is no mark");
    let (bare, _) = census(
        "// PROCESS-BOUNDARY: another engine\nlet run = || {\n    common::batten_as(&e)\n};\n",
    );
    assert_eq!(
        bare, 0,
        "a call opening a closure's body is marked above the closure"
    );
    let (count, _) = marked(
        "// PROCESS-BOUNDARY: a kill\nlet a = spawned_batten();\nlet b = spawned_batten();\n// PROCESS-BOUNDARY:\nlet c = spawned_batten();\n",
    );
    assert_eq!(
        count, 1,
        "a reasoned mark counts as marked; bare and reasonless do not"
    );
}

/// MARKING IS NO WAY OUT OF THE COUNT (17 Dec): a spawn marked
/// `PROCESS-BOUNDARY` rises this count, so the only way to lower the
/// unmarked count without raising this one is to move the spawn in process.
#[test]
fn boundary_marks_only_ratchet_down() {
    let committed: usize = batten::fsio::stream::source_text(at_root(BOUNDARIES))
        .expect("the boundary baseline is committed")
        .trim()
        .parse()
        .expect("the boundary baseline is one number");
    let (count, _) = tree_census_with(&at_root("crates/batten/tests"), &marked);
    assert!(
        count <= committed,
        "{count} PROCESS-BOUNDARY spawns, {committed} allowed ({BOUNDARIES}): a mark does not \
         move a spawn; move it in process, or admit the new boundary"
    );
    assert!(
        count >= committed,
        "{count} PROCESS-BOUNDARY spawns, below the committed {committed}: lower {BOUNDARIES} \
         to {count} so the ratchet holds the gain"
    );
}

/// Sentences that once told an author to test behaviour through the binary.
const LICENSES: &[&str] = &[
    "Prefer adding here over unit tests",
    "Prefer end-to-end tests over the",
    "over the **compiled binary** is the tier",
    "Assert it in the second tier over the compiled binary",
    "the subject of an end-to-end test is the compiled binary",
    "scripted answer per argv",
];

/// The committed ceiling on unannotated real-tool call sites in the suite
/// (CLOUD-3135): a fixture crate built or run with cargo/nextest, or a real
/// TLS host. Each is a seam a case swaps for its in-memory form
/// (`rules/rust.md`'s seam table: the `Suite` fake, a forge handed its
/// stand-in with `with_answering`).
const TOOL_BASELINE: &str = "bench/suites/TOOL_SPAWNS";

/// The calls that reach a real suite tool or a real TLS host from a case.
const TOOL_SPAWNERS: &[&str] = &["Program::Cargo", "https_host(", "tls_serve(", "tls_www("];

/// `(unannotated, annotated-without-reason)` real-tool call sites in `source`.
fn tool_census(source: &str) -> (usize, usize) {
    static CALL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| pattern(TOOL_SPAWNERS));
    census_of(&CALL, source)
}

/// THE TROPHY'S SEAMS AS A RATCHET (CLOUD-3135; operator, 16 Dec: the shape
/// kept regrowing because only prose named it). A new real cargo/nextest run
/// or TLS host in a case is red unless the process or transport IS the
/// subject (`// PROCESS-BOUNDARY: <reason>`); a seam adopted lowers the count.
/// The fakes the suite's cases lean on: the name the contract case is marked
/// with (`// CONTRACT: <fake>`), the identifier the case runs the fake by,
/// and the identifier it runs the REAL boundary by. A new fake is added here,
/// and with it owes its contract case.
const FAKES: &[(&str, &str, &str)] = &[
    ("in_process", "in_process", "spawned_batten"),
    ("memory_host", "memory_host", "https_host"),
    ("memory_www", "memory_www", "live"),
    ("PromiseSuite", "PromiseSuite", "seed_reach"),
    ("kill_point", "Armed", "Killed"),
    ("collecting_streams", "verify", "spawned_batten"),
    ("host_env", "HostEnv", "env_child"),
    ("git_cli", "run_with", "scripted_fixture_read_only"),
    ("smart_http", "answer", "scripted_fixture_writable"),
    ("lap_env", "lap_settings_said", "lap_env_child"),
    ("clock_fake", "fake_at", "host"),
    ("rest_fixture", "at", "live"),
    ("files", "Memory", "Disk"),
    ("unit_stores", "InMemory", "OnDisk"),
    ("mcp_served", "mcp_served", "network"),
];

/// THE RECORDED BASE EACH CONTRACT REPLAYS (`rules/rust.md`, slice step 2):
/// the fake, and the committed recording of the real system's own answer —
/// relative to this package — that its contract case replays. The trophy's
/// thin top: the double is proven against what the real boundary really said,
/// and the cases' factories build from the same recording.
const RECORDINGS: &[(&str, &str)] = &[
    ("rest_fixture", "tests/fixtures/forge"),
    (
        "memory_www",
        "tests/fixtures/forge/claude-code/agent-proxy/release-200.yaml",
    ),
    ("PromiseSuite", "tests/fixtures/suite/units-list.json"),
    ("git_cli", "tests/fixtures/git_cli_contract.sh"),
    ("smart_http", "tests/fixtures/smart_http_contract.sh"),
    ("mcp_served", "tests/fixtures/mcp/session-toolbox.yaml"),
    ("files", "tests/fixtures/files/initialised"),
    (
        "memory_host",
        "tests/it/snapshots/it__receipt_publish__the_in_memory_store_holds_what_the_real_one_does.snap",
    ),
    (
        "in_process",
        "tests/it/common/snapshots/it__common__an_in_process_call_answers_as_the_spawn_it_replaces.snap",
    ),
    (
        "host_env",
        "tests/it/common/snapshots/it__common__a_scoped_var_answers_as_a_childs_own_environment_does.snap",
    ),
    (
        "lap_env",
        "tests/it/common/snapshots/it__common__a_runs_lap_env_answers_as_a_childs_own_environment_does.snap",
    ),
    (
        "collecting_streams",
        "tests/it/snapshots/it__land_verify_advice__an_in_process_lap_stores_what_a_spawned_one_does.snap",
    ),
    (
        "kill_point",
        "tests/it/snapshots/it__receipt_conformance__armed_stop_K3.snap",
    ),
    (
        "clock_fake",
        "../batten-ambient/src/snapshots/batten_ambient__clock__tests__the_fake_clock_answers_as_the_host_clock_does.snap",
    ),
    (
        "unit_stores",
        "../batten-facts/src/snapshots/batten_facts__unit_store__tests__the_in_memory_stores_answer_what_the_disk_stores_answer.snap",
    ),
];

/// The fakes still OWED a recorded base (CLOUD-2904): a ratchet that only
/// shrinks. A fake leaves this list in the commit that records its base.
const UNRECORDED: &[&str] = &[];

/// EVERY FAKE'S CONTRACT REPLAYS A RECORDING, or is owed one on a list that
/// only shrinks (operator 19 Dec: "use snapshot/recorder e2e to create fixtures
/// that can be used to provably drive the integration heavy suite"). Red on:
/// a `FAKES` row in neither list, or in both; a recording that is not
/// committed; a contract case whose file never names its recording; a name
/// in `UNRECORDED` that `FAKES` no longer holds.
#[test]
fn every_fake_is_proven_against_a_recording_or_owed_one() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = package.join("..");
    let mut wrong = Vec::new();
    for (fake, _, _) in FAKES {
        let recorded = RECORDINGS.iter().find(|(name, _)| name == fake);
        let owed = UNRECORDED.contains(fake);
        match (recorded, owed) {
            (None, false) => wrong.push(format!("{fake}: no recording and not owed one")),
            (Some(_), true) => wrong.push(format!("{fake}: recorded, so leave UNRECORDED")),
            _ => {}
        }
    }
    for owed in UNRECORDED {
        if !FAKES.iter().any(|(fake, _, _)| fake == owed) {
            wrong.push(format!("{owed}: owed a recording but no longer in FAKES"));
        }
    }
    for (fake, recording) in RECORDINGS {
        if !package.join(recording).exists() {
            wrong.push(format!("{fake}: {recording} is not committed"));
            continue;
        }
        let name = Path::new(recording)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let marker = format!("// CONTRACT: {fake}\n");
        let replays = contract_files(&workspace)
            .into_iter()
            .any(|text| text.contains(&marker) && text.contains(&name));
        if !replays {
            wrong.push(format!(
                "{fake}: its contract case's file never names {name}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The text of every `.rs` file under `dir` that marks a contract case.
fn contract_files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .expect("read the workspace")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_none_or(|name| name != "target") {
                    stack.push(path);
                }
                continue;
            }
            if path.extension().is_some_and(|ext| ext == "rs")
                && path
                    .file_name()
                    .is_none_or(|name| name != "binary_spawn_ratchet.rs")
            {
                let text = batten::fsio::stream::source_text(&path).expect("read a case file");
                if text.contains("// CONTRACT: ") {
                    found.push(text);
                }
            }
        }
    }
    found
}

/// The names that swap the network transport for a closure: a contract case
/// naming one compares a fake against a fake. The process slot
/// (`fetch::stand_in`) is deleted (18 Dec, AU27); a run is handed its
/// stand-in as a `StandIn` on its forge with `with_answering`.
const STAND_INS: &[&str] = &["with_answering", "StandIn"];

/// What a `// CONTRACT:` function lacks to prove its fake, or `None` when it
/// runs the fake and the real boundary and compares them.
fn contract_shortfall(
    function: &ra_ap_syntax::ast::Fn,
    (runs_fake, runs_real): (&str, &str),
) -> Option<String> {
    use ra_ap_syntax::{AstNode as _, ast};
    let names: std::collections::BTreeSet<String> = function
        .syntax()
        .descendants_with_tokens()
        .filter_map(ra_ap_syntax::NodeOrToken::into_token)
        .filter(|token| token.kind() == ra_ap_syntax::SyntaxKind::IDENT)
        .map(|token| token.text().to_owned())
        .collect();
    // A FAKE TRANSPORT IS NEVER THE REAL SIDE (CLOUD-2904 AU23): the first
    // `rest_fixture` case named the live client, compared, and passed — over
    // `fetch::stand_in`, so it proved two fakes agree. A contract case that
    // installs a stand-in itself is refused whatever else it names.
    if let Some(stand_in) = STAND_INS.iter().find(|ident| names.contains(**ident)) {
        return Some(format!("installs `{stand_in}`, so its real side is a fake"));
    }
    let compares = function
        .syntax()
        .descendants()
        .filter_map(ast::MacroCall::cast)
        .any(|call| {
            call.path()
                .is_some_and(|path| path.syntax().text() == "assert_eq")
        });
    (!(names.contains(runs_fake) && names.contains(runs_real) && compares))
        .then(|| format!("does not run both {runs_fake} and {runs_real} and compare them"))
}

/// EVERY FAKE IS PROVEN AGAINST WHAT IT FAKES (AGENTS.md rule 2;
/// rules/rust.md): the trophy's thin e2e tier. Each `// CONTRACT: <fake>`
/// case, read as syntax, is a function that names the fake, names the real
/// boundary [`FAKES`] pairs it with, and compares them with `assert_eq!`. A
/// marker alone proves nothing, so a marker alone fails here.
///
/// Fails by: a listed fake with no marked case; a marker naming a fake not
/// listed; or a marked function that never runs the real side, or never
/// compares the two.
#[test]
fn every_fake_is_proven_against_what_it_fakes() {
    use ra_ap_syntax::{AstNode as _, ast, ast::HasName as _};
    // EVERY CRATE (18 Dec): a contract case may live beside its fake.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut proven = std::collections::BTreeSet::new();
    let mut unproven = Vec::new();
    let mut stack = vec![dir];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read tests/it").flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs")
                || path
                    .file_name()
                    .is_some_and(|name| name == "binary_spawn_ratchet.rs")
            {
                continue;
            }
            let text = batten::fsio::stream::source_text(&path).expect("read a case file");
            if !text.contains("// CONTRACT: ") {
                continue;
            }
            let batten_facts::facts::Look::Is(file) =
                batten_facts::source::rust_tree(&text, ra_ap_syntax::Edition::Edition2024)
            else {
                panic!("{} did not parse", path.display());
            };
            for comment in file
                .syntax()
                .descendants_with_tokens()
                .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                .filter(|token| token.kind() == ra_ap_syntax::SyntaxKind::COMMENT)
            {
                let Some(fake) = comment.text().strip_prefix("// CONTRACT: ") else {
                    continue;
                };
                let fake = fake.trim();
                let (_, runs_fake, runs_real) = FAKES
                    .iter()
                    .find(|(listed, _, _)| *listed == fake)
                    .unwrap_or_else(|| {
                        panic!(
                            "{}: `// CONTRACT: {fake}` names no fake in FAKES",
                            path.display()
                        )
                    });
                // The function the marker documents, or the one it sits in.
                let function = comment
                    .parent_ancestors()
                    .find_map(ast::Fn::cast)
                    .or_else(|| {
                        comment
                            .siblings_with_tokens(ra_ap_syntax::Direction::Next)
                            .filter_map(ra_ap_syntax::NodeOrToken::into_node)
                            .find_map(ast::Fn::cast)
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "{}: `// CONTRACT: {fake}` marks no function",
                            path.display()
                        )
                    });
                match contract_shortfall(&function, (runs_fake, runs_real)) {
                    None => {
                        proven.insert(fake.to_owned());
                    }
                    Some(shortfall) => unproven.push(format!(
                        "{}: {:?} is marked `// CONTRACT: {fake}` but {shortfall}",
                        path.display(),
                        function.name().map(|name| name.text().to_string())
                    )),
                }
            }
        }
    }
    assert!(unproven.is_empty(), "{}", unproven.join("\n"));
    let listed: std::collections::BTreeSet<String> = FAKES
        .iter()
        .map(|(fake, _, _)| (*fake).to_owned())
        .collect();
    assert_eq!(
        proven, listed,
        "every fake in FAKES has a contract case proving it"
    );
}

#[test]
fn real_tool_count_only_ratchets_down() {
    let (bare, _) = tool_census("let x = command(&Program::Cargo);\nlet h = https_host(n, v);\n");
    assert_eq!(bare, 2, "each real-tool call counts");
    let committed: usize = batten::fsio::stream::source_text(at_root(TOOL_BASELINE))
        .expect("the tool baseline is committed")
        .trim()
        .parse()
        .expect("the tool baseline is one number");
    let (bare, reasonless) = tree_census_with(&at_root("crates/batten/tests"), &tool_census);
    assert_eq!(
        reasonless, 0,
        "{reasonless} real-tool call(s) carry `{MARKER}` with no reason"
    );
    assert!(
        bare <= committed,
        "{bare} unannotated real-tool calls, {committed} allowed ({TOOL_BASELINE}): swap the \
         new one for its seam (the `Suite` fake, a forge `with_answering`), or mark a case whose \
         subject IS the tool with `{MARKER} <reason>`"
    );
    assert!(
        bare >= committed,
        "{bare} unannotated real-tool calls, below the committed {committed}: lower \
         {TOOL_BASELINE} to {bare}"
    );
}

fn prose_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            prose_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
}

#[test]
fn no_prose_licenses_a_binary_spawn() {
    let mut files = vec![at_root("AGENTS.md")];
    for dir in ["rules", ".serena/memories", "skills", ".claude/skills"] {
        prose_files(&at_root(dir), &mut files);
    }
    let mut hits = Vec::new();
    for file in &files {
        let text = batten::fsio::stream::source_text(file).unwrap();
        for phrase in LICENSES {
            if text.contains(phrase) {
                hits.push(format!("{}: {phrase}", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "prose licenses testing behaviour through the binary; the trophy is in-process, \
         with the binary only at a `{MARKER}` site:\n{}",
        hits.join("\n")
    );
}

#[test]
fn binary_spawn_count_only_ratchets_down() {
    let committed: usize = batten::fsio::stream::source_text(at_root(BASELINE))
        .expect("the spawn baseline is committed")
        .trim()
        .parse()
        .expect("the spawn baseline is one number");
    let (bare, reasonless) = tree_census(&at_root("crates/batten/tests"));
    assert_eq!(
        reasonless, 0,
        "{reasonless} spawn(s) carry `{MARKER}` with no reason; name the boundary under test"
    );
    assert!(
        bare <= committed,
        "{bare} unannotated binary spawns, {committed} allowed ({BASELINE}): move the new case \
         in-process, or mark a true process-boundary case with `{MARKER} <reason>`"
    );
    assert!(
        bare >= committed,
        "{bare} unannotated binary spawns, below the committed {committed}: lower {BASELINE} \
         to {bare} so the ratchet holds the gain"
    );
}
