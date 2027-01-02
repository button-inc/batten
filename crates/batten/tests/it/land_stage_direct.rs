//! `gate run twice`, over the committed table: every spelling of rerunning a
//! land or verify stage out of band is refused, and the development forms
//! beside it are not.
//!
//! # In process, one module, one harness
//!
//! The module reads `input.call.programs`, `task-programs` and `step-programs`
//! and parses nothing, so a spelling's verdict is a property of the engine's
//! reading, which is library code: [`batten::hook::module_input`] builds the
//! document `adjudicate` builds. Each spelling is judged in process against the
//! module compiled once, with the committed manifests' task bodies read once
//! and never recorded ([`batten::taskset::bodies`]), so the live checkout's
//! receipt never moves (CLOUD-2253). No binary per spelling and no tree copy.
//!
//! One case stays end to end: `a_spelling_another_row_owns_is_still_refused`
//! asserts that ANOTHER row refuses a spelling, which only the whole table
//! answers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// The verdict this row raises.
const VERDICT: &str = "gate run twice";

/// A Claude Code `PreToolUse` envelope carrying a shell command, backgrounded or
/// not.
fn bash_payload(command: &str, background: bool) -> String {
    let escaped = batten_facts::json::to_string(command).expect("a command is encodable");
    format!(
        "{{\"hook_event_name\":\"PreToolUse\",\"tool_name\":\"Bash\",\
         \"tool_input\":{{\"command\":{escaped},\"run_in_background\":{background}}}}}"
    )
}

/// A copy of the committed tree, with its task receipt minted as a session start
/// mints it.
///
/// NEVER THE LIVE CHECKOUT (CLOUD-2253). Minting there rewrote the receipt of
/// the clone running the suite, so a run of this file flipped how the session's
/// next `mise run test:filter …` was read: followed into its body while fresh,
/// fail-closed while stale. The copy also keeps the live lap's singleton locks
/// out of the reading, so a `mise run land` row is refused by this row alone.
/// Of `crates/`, three quarters of the tree, only what names a binary is kept:
/// the manifests and binary roots a `cargo run` naming none resolves through
/// (`hook::manifest_binary`). One copy per test process, named by its pid, as
/// nextest runs each case in a process of its own.
fn root() -> std::path::PathBuf {
    let live = common::at_root(".");
    let root = common::scratch(&format!("land-stage-direct-{}", std::process::id()));
    for path in common::git_in(&live, &["ls-files", "-z"]).split('\0') {
        let names_a_binary = path.ends_with("/Cargo.toml")
            || path.ends_with("/src/main.rs")
            || path.contains("/src/bin/");
        if path.is_empty() || (path.starts_with("crates/") && !names_a_binary) {
            continue;
        }
        let target = root.join(path);
        std::fs::create_dir_all(target.parent().expect("a tracked path has a parent"))
            .expect("create the copy's directory");
        std::fs::copy(live.join(path), &target).expect("copy a tracked file");
    }
    common::init_repo(&root);
    let minted = batten::taskset::refresh(
        &batten_fsio::disk::Disk,
        &batten_ambient::host::HostEnv::default(),
        &root,
        &[batten::facts::TaskQuery {
            manifest: String::from("mise.toml"),
            node: String::from("tasks"),
        }],
    );
    assert!(
        matches!(minted, batten::facts::Look::Is(_)),
        "the task receipt must mint over the committed manifest"
    );
    root
}

/// The module, compiled once, and the committed manifests' task bodies.
struct Judge {
    root: std::path::PathBuf,
    bodies: batten::taskset::TaskBodies,
    bundle: batten::policy::Bundle,
}

/// The module this suite judges, relative to the root.
const MODULE: [&str; 2] = ["policy", "land-stage-direct.rego"];

/// The stage chain the committed manifest carries, reduced to its shape
/// (CLOUD-2904): `verify` reaches `verify:gated`, which runs the policy stage;
/// `land` runs the lap; `lint:clippy` receipts a step through `batten step run`;
/// and `test:filter` runs the suite. Every spelling below reaches a stage
/// through one of these; reading the whole committed `mise.toml` for them cost
/// each case its 10 ms. That the committed tasks still reach those programs is the module's
/// own `task-programs` derivation, which the binary case below runs.
const STAGE_TASKS: &str = r#"
[tasks.land]
run = "batten land lap"

[tasks.verify]
run = ["mise run verify:gated"]

[tasks."verify:gated"]
run = "batten enforce --half live"

[tasks.ci]
run = "cargo build"

[tasks."lint:clippy"]
run = "batten step run lint:clippy -- cargo clippy --workspace --all-targets --all-features -- -D warnings"

[tasks."test:filter"]
run = "cargo nextest run --workspace --no-fail-fast"

[tasks.deny]
run = "batten step run deny -- cargo deny check"

[tasks.semver]
run = "batten step run semver -- batten semver check"

[tasks."hk-drift"]
run = "batten step run hk-drift -- batten hk drift"

[tasks."policy-test"]
run = "batten step run policy-test -- batten policy test"

[tasks."perf-gate"]
run = "batten step run perf-gate -- batten perf gate"

[tasks."cross-check"]
run = "batten step run cross-check -- env RUSTFLAGS='-D warnings' cargo check --workspace --all-targets --target x86_64-pc-windows-gnu --target x86_64-unknown-linux-musl"
"#;

fn judge() -> &'static Judge {
    static JUDGE: std::sync::OnceLock<Judge> = std::sync::OnceLock::new();
    JUDGE.get_or_init(|| {
        let root = common::scratch(&format!("land-stage-tasks-{}", std::process::id()));
        common::write(&root, "mise.toml", STAGE_TASKS);
        let bodies = batten::taskset::bodies(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            &[batten::facts::TaskQuery {
                manifest: String::from("mise.toml"),
                node: String::from("tasks"),
            }],
        );
        assert!(
            matches!(bodies, batten::facts::Look::Is(_)),
            "the committed manifests must yield task bodies"
        );
        // THROUGH THE SHARED CACHE (CLOUD-2904): the committed module, loaded as
        // the hook path loads it, so its bytecode is read from the
        // content-keyed entry the first process to decide it wrote. Compiled
        // with `policy::compile`, every case's process paid the compile cold.
        common::scratch_state_root();
        let row: batten::config_model::Rule =
            batten_facts::json::from_value(batten_facts::json::json!({
                "id": "gate run twice",
                "kind": "policy",
                "scope": "mediated_call",
                "module": MODULE.join("/"),
                "severity": "deny",
            }))
            .expect("the row the committed config declares");
        let bundle = batten::policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::disk::Disk,
            ),
            &common::at_root("."),
            &[row],
            batten::policy::Vocabulary::EMPTY,
            batten::policy::ModuleChecks::SkipOnHotPath,
            None,
        )
        .expect("the module loads")
        .remove(0);
        Judge {
            root,
            bodies,
            bundle,
        }
    })
}

/// Whether THIS module refuses `command`, and the document it judged.
fn refused(command: &str, background: bool) -> (bool, String) {
    let judge = judge();
    let envelope = batten::hook::decode(
        batten::config_model::Harness::ClaudeCode,
        &bash_payload(command, background),
    )
    .expect("the payload decodes");
    let stop = batten::stop::StopFacts::default();
    let at = judge.root.to_string_lossy().into_owned();
    let reach = batten::hook::Reach {
        cwd: Some(at.clone()),
        roots: Some(vec![at]),
        home: None,
        grade: None,
    };
    let facts = batten::hook::Facts::none(&stop)
        .with_task_bodies(&judge.bodies)
        .with_reach(&reach);
    // ONLY THE KEYS THIS MODULE READS (CLOUD-2904), as the hook builds it.
    let input =
        batten::hook::module_input_for(&envelope, &facts, [&judge.bundle]).expect("the document");
    let raised = match batten::policy::deny(&judge.bundle, &input) {
        batten::facts::Look::Is(violations) => violations
            .iter()
            .any(|violation| violation.verdict == VERDICT),
        _ => panic!("the module could not judge:\n{input}"),
    };
    (raised, input)
}

/// The whole table's answer, through the binary: for the one case that asks
/// what ANOTHER row decides.
fn adjudicated(root: &std::path::Path, command: &str, background: bool) -> String {
    common::stdout(&common::run_with_stdin(
        root,
        &["adjudicate", "--harness", "claude-code"],
        &bash_payload(command, background),
    ))
}

/// Every command in `table` is refused by THIS row.
fn all_refused(table: &[(&str, bool)]) {
    let escaped: Vec<String> = table
        .iter()
        .filter_map(|(command, background)| {
            let (raised, input) = refused(command, *background);
            (!raised).then(|| format!("{command} (background: {background})\n{input}"))
        })
        .collect();
    assert!(
        escaped.is_empty(),
        "each spelling must be refused as `{VERDICT}`:\n{}",
        escaped.join("\n")
    );
}

/// No command in `table` is refused by this row. Another row may refuse one;
/// that is that row's business, and asserting a bare allow would couple this
/// suite to every other gate on the table.
fn none_refused(table: &[(&str, bool)]) {
    let raised: Vec<String> = table
        .iter()
        .filter_map(|(command, background)| {
            let (raised, input) = refused(command, *background);
            raised.then(|| format!("{command} (background: {background})\n{input}"))
        })
        .collect();
    assert!(
        raised.is_empty(),
        "these are not a stage rerun and must not raise `{VERDICT}`:\n{}",
        raised.join("\n")
    );
}

/// `batten enforce`, through every program spelling and every shell construct
/// the plan lists. The first rows are the incident itself.
#[test]
fn every_spelling_of_enforce_is_refused() {
    // ONE CASE PER SPELLING (CLOUD-2904): judging all 48 in one process was
    // 72 ms solo, each call ~9M Ir of reach and module evaluation. Each
    // spelling is its own `enforce_spelled::sNN`; this case holds the table and
    // its slots to each other, and judges the incident row.
    assert_eq!(
        enforce_spelled::SLOTS,
        ENFORCE.len(),
        "every spelling has exactly one slot"
    );
    all_refused(&ENFORCE[..1]);
}

/// One `ENFORCE` spelling.
fn enforce_at(index: usize) {
    all_refused(&[ENFORCE[index]]);
}

mod enforce_spelled {
    super::spelled!(super::enforce_at; s00 0, s01 1, s02 2, s03 3, s04 4, s05 5, s06 6, s07 7, s08 8, s09 9, s10 10, s11 11, s12 12, s13 13, s14 14, s15 15, s16 16, s17 17, s18 18, s19 19, s20 20, s21 21, s22 22, s23 23, s24 24, s25 25, s26 26, s27 27, s28 28, s29 29, s30 30, s31 31, s32 32, s33 33, s34 34, s35 35, s36 36, s37 37, s38 38, s39 39, s40 40, s41 41, s42 42, s43 43, s44 44, s45 45, s46 46, s47 47,);
}

/// Every spelling of `batten enforce` the plan lists.
const ENFORCE: &[(&str, bool)] = &[
    (
        "mise exec -- cargo run -p batten -- enforce --half live",
        false,
    ),
    (
        "mise exec -- cargo run -p batten -- enforce --half live",
        true,
    ),
    ("batten enforce", false),
    ("batten enforce --half tree", true),
    ("./target/debug/batten enforce --half live", false),
    ("./target/release/batten enforce", false),
    ("mise x -- cargo run -p batten -- enforce", false),
    (
        "mise exec -- cargo run -q -p batten -- enforce --half live",
        false,
    ),
    (
        "mise exec -- cargo run --quiet --package batten -- enforce",
        false,
    ),
    ("mise exec -- cargo run --bin batten -- enforce", false),
    ("env X=1 batten enforce", false),
    ("X=1 batten enforce", false),
    ("time batten enforce", false),
    ("(batten enforce)", false),
    ("{ batten enforce; }", false),
    ("! batten enforce", false),
    ("command batten enforce", false),
    ("exec batten enforce", false),
    ("timeout 600 batten enforce", false),
    ("if true; then batten enforce; fi", false),
    ("bash -c 'batten enforce'", false),
    ("sh -c \"batten enforce --half live\"", false),
    ("bash -lc 'cargo run -p batten -- enforce'", false),
    ("bash -c 'sh -c \"batten enforce\"'", false),
    ("bash -c 'batten enforce \"unterminated'", false),
    ("eval 'batten enforce'", false),
    ("eval batten enforce", false),
    ("echo live | xargs batten enforce --half", false),
    ("xargs batten enforce", false),
    ("echo $(batten enforce)", false),
    ("out=$(mise exec -- cargo run -p batten -- enforce)", false),
    ("echo `batten enforce`", false),
    ("true && batten enforce", false),
    ("true; batten enforce", false),
    ("false || batten enforce", false),
    ("batten enforce | tail -5", false),
    ("cd /tmp\nbatten enforce", false),
    (
        "batten step run enforce-tree -- cargo run --quiet -p batten -- enforce --half tree",
        false,
    ),
    ("batten enforce \"unterminated", false),
    ("env -S 'batten enforce'", false),
    ("env -S \"batten enforce --half live\"", false),
    ("env --split-string='batten enforce'", false),
    ("watch -n 5 batten enforce", false),
    ("find . -maxdepth 0 -exec batten enforce \\;", false),
    ("find . -maxdepth 0 -execdir batten enforce {} +", false),
    ("find . -maxdepth 0 -ok batten enforce \\;", false),
    // No `-p`/`--bin`: the workspace's one binary, resolved from the
    // manifest as cargo resolves it.
    ("mise exec -- cargo run -- enforce", false),
    ("mise exec -- cargo run -q -- enforce --half live", false),
];

/// The lap's own verbs, outside `mise run land` backgrounded.
#[test]
fn every_spelling_of_a_lap_verb_is_refused() {
    all_refused(&[
        ("batten land verify", true),
        ("batten land lap", false),
        ("bash -c 'batten land lap'", false),
        ("mise exec -- cargo run -q -p batten -- land lap", false),
    ]);
}

/// A task is refused for what it REACHES: `verify` reaches `batten-check`'s
/// `enforce` and `test:cargo`'s unfiltered suite, `land` reaches the lap.
#[test]
fn every_spelling_of_a_stage_task_is_refused() {
    // ONE CASE PER SPELLING (CLOUD-2904), as `every_spelling_of_enforce_is_refused`.
    assert_eq!(
        stage_spelled::SLOTS,
        STAGE.len(),
        "every spelling has exactly one slot"
    );
    all_refused(&STAGE[..1]);
}

/// One `STAGE` spelling.
fn stage_at(index: usize) {
    all_refused(&[STAGE[index]]);
}

mod stage_spelled {
    super::spelled!(super::stage_at; s00 0, s01 1, s02 2, s03 3, s04 4, s05 5, s06 6, s07 7, s08 8, s09 9, s10 10, s11 11, s12 12, s13 13, s14 14, s15 15,);
}

/// Every spelling of a stage task the plan lists.
const STAGE: &[(&str, bool)] = &[
    // `test:cargo` and `batten-check` are not tasks since CLOUD-2974
    // (a24a4cf21): their steps are `[[step]]` rows, judged by program below.
    ("mise run verify", true),
    ("mise run verify", false),
    ("mise r verify", true),
    ("mise run -- verify", true),
    ("mise run verify:gated", true),
    ("mise tasks run verify", true),
    ("mise -C . run verify", true),
    ("mise verify", true),
    ("mise run land", false),
    ("bash -c 'mise run verify'", true),
    ("cd /tmp && mise run verify", true),
    ("mise run verify && git push", true),
    ("mise watch verify", true),
    ("mise watch -t verify", true),
    ("mise watch --task=verify", true),
    ("eval mise run verify", true),
];

/// The workspace suite, run around the receipted `test:cargo` step.
#[test]
fn an_unfiltered_suite_is_refused() {
    all_refused(&[
        (
            "mise exec -- cargo nextest run --workspace --no-fail-fast",
            true,
        ),
        ("mise exec -- cargo nextest run", true),
        ("mise exec -- cargo test", true),
        ("mise exec -- cargo test --workspace", true),
        ("mise exec -- cargo +stable test", true),
        ("mise exec -- cargo nextest run -p batten", true),
        // The exact spelling a coordinator ran and killed: `-p` scopes the
        // package, which here is the workspace, and filters no test.
        (
            "mise exec -- cargo nextest run -p batten --no-fail-fast --color never",
            true,
        ),
        ("mise exec -- cargo test -p batten --no-fail-fast", true),
        ("bash -c 'cargo nextest run --workspace'", true),
        (
            "mise exec -- cargo nextest run --test it --test other",
            true,
        ),
        ("mise exec -- cargo nextest run --tests", true),
    ]);
}

/// Spellings another row ANSWERS FIRST. A mediated call gets one decision, and
/// the typed shape rows are judged before modules: a bare `cargo` is
/// `pin table other`'s, a trailing `&` is `detached-call`'s. Each is still a
/// refusal, which is what the plan asks of every spelling; the same stage under
/// a spelling those rows do not own is asserted as THIS row's above
/// (`mise exec -- cargo …`, a `-c` script).
#[test]
fn a_spelling_another_row_owns_is_still_refused() {
    let root = root();
    let open: Vec<String> = [
        ("cargo run -p batten -- enforce", false),
        ("cargo run -q -p batten -- enforce --half live", false),
        ("cargo run --quiet --package batten -- enforce", false),
        ("cargo run --bin batten -- enforce", false),
        ("cargo run -q -p batten -- land lap", false),
        ("nohup batten enforce &", false),
        ("cargo nextest run", true),
        ("cargo nextest run --workspace", true),
        ("cargo test", true),
        ("cargo test --workspace", true),
        ("cargo +stable test", true),
        ("cargo nextest run -p batten", true),
        // Not bare `cargo clippy`: `lint:clippy` is a `clippy-driver` test build
        // (CLOUD-2907 H3), so no step runs it, and the pin row runs it under the
        // pin instead of refusing it (CLOUD-2633).
        (
            "env CARGO_TARGET_DIR=target/clippy cargo clippy --all-targets",
            true,
        ),
    ]
    .iter()
    .filter_map(|(command, background)| {
        let out = adjudicated(&root, command, *background);
        (!out.contains("\"deny\"")).then(|| format!("{command}\n{out}"))
    })
    .collect();
    assert!(
        open.is_empty(),
        "each must be refused:\n{}",
        open.join("\n")
    );
}

/// The sanctioned lap: `mise run land`, backgrounded.
/// What a `[[step]]` receipts, run outside that step: re-execution the lap pays
/// again, with nothing kept (step 21). The set is derived from the committed
/// manifest's `step run` lines, so each row names a program a step runs today.
#[test]
fn a_receipted_steps_program_run_outside_it_is_refused() {
    all_refused(&[
        (
            "mise exec -- cargo clippy -q --all-targets -- -D warnings",
            true,
        ),
        ("mise exec -- cargo clippy --workspace", true),
        (
            "mise exec -- env CARGO_TARGET_DIR=target/clippy cargo clippy --all-targets",
            true,
        ),
        ("bash -c 'cargo clippy --all-targets'", true),
        ("mise exec -- cargo deny check", true),
        (
            "mise exec -- cargo check --workspace --target x86_64-pc-windows-gnu --target x86_64-unknown-linux-musl",
            true,
        ),
        (
            "mise exec -- cargo run --quiet -p batten -- policy test",
            true,
        ),
        ("batten semver check", true),
        ("batten hk drift", false),
        ("mise exec -- cargo run -q -p batten -- perf gate", true),
    ]);
}

/// Fails by: a one-package clippy read as the workspace `lint:clippy` stage,
/// which left an 881 s lap as the only route to a lint verdict (CLOUD-2806).
/// The package is part of what cargo builds, so a different selection is
/// development and keeps nothing the lap would reuse.
#[test]
fn a_single_package_clippy_is_not_a_stage() {
    none_refused(&[
        (
            "mise exec -- cargo clippy -q -p batten --all-targets -- -D warnings",
            true,
        ),
        (
            "mise exec -- cargo clippy -p batten-codemods --all-targets",
            true,
        ),
        // Not `batten-base`: `lint:clippy:base` receipts that package's clippy,
        // so a one-package run of it IS that stage. `batten-fsio` has no row of
        // its own; the workspace row reaches it without selecting it.
        ("cargo clippy --package=batten-fsio", true),
    ]);
}

/// A stage run from a script file, a shebang file or a sourced file is the
/// stage (#1276, step 23): the reach reads the file the shell runs.
#[test]
fn a_stage_inside_a_script_file_is_refused() {
    let dir =
        crate::common::outside_tmp().join(format!("batten-stage-script-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let plain = dir.join("ship.sh");
    std::fs::write(&plain, "set -e\nbatten enforce --half live\n").unwrap();
    let banged = dir.join("ship-banged");
    std::fs::write(&banged, "#!/usr/bin/env bash\nbatten enforce\n").unwrap();
    let sourced = dir.join("lib.sh");
    std::fs::write(&sourced, "batten enforce\n").unwrap();
    let (plain, banged, sourced) = (
        plain.to_str().unwrap().to_owned(),
        banged.to_str().unwrap().to_owned(),
        sourced.to_str().unwrap().to_owned(),
    );
    // The incident: every landing of one session ran as `sh ship<N>.sh`.
    all_refused(&[
        (&format!("sh {plain}"), false),
        (&format!("bash -e {plain}"), false),
        (&format!("mise exec -- bash {plain}"), false),
        (&banged, false),
        (&format!("source {sourced}"), false),
        (&format!(". {sourced}"), false),
    ]);
    // A file that only NAMES the stage runs nothing: covered without a shell by
    // `a_stage_a_python_script_spawns_is_refused`'s harmless case.
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stage a Python program spawns with literal arguments is the stage
/// (#1276, CLOUD-2775): the reach reads the interpreter's spawn calls.
#[test]
fn a_stage_a_python_script_spawns_is_refused() {
    // A repository of its own: only this module judges here, so no other
    // row's refusal needs fencing off, and discovery from the script's
    // directory must not climb into the live checkout (CLOUD-2904).
    let dir = common::scratch_repo("stage-python-spawn");
    let script = dir.join("ship.py");
    std::fs::write(
        &script,
        "import subprocess\nsubprocess.run(['batten', 'enforce', '--half', 'live'])\n",
    )
    .unwrap();
    let inline =
        String::from("python3 -c \"import subprocess; subprocess.run(['batten', 'enforce'])\"");
    all_refused(&[
        (&format!("python3 {}", script.display()), false),
        (&inline, false),
    ]);
    let harmless = dir.join("echo.py");
    std::fs::write(&harmless, "print('batten enforce')\n").unwrap();
    none_refused(&[(&format!("python3 {}", harmless.display()), false)]);
}

/// A TASK'S FORWARDED WORDS ARE PART OF WHAT IT RUNS (CLOUD-2837). mise appends
/// the words after a task's name to its run line, so `mise run test:filter --
/// -E '<filter>'` runs a filtered `cargo nextest run` — selection, which the
/// rule admits — while the bare task still runs the whole workspace suite and
/// is still refused. Fails by: the task followed into its body with the
/// forwarded words dropped, so every filtered run of the task read as the
/// suite.
#[test]
fn a_task_handed_a_filter_is_selection_not_the_stage() {
    none_refused(&[
        (
            "mise run test:filter -- -p batten --test it -E 'test(/forced_push|land_stage/)'",
            true,
        ),
        ("mise run test:filter -- -E 'test(/forced_push/)'", true),
        ("mise run test:filter -p batten forced_push", true),
    ]);
    all_refused(&[
        ("mise run test:filter", true),
        ("mise run test:filter -- -p batten", true),
    ]);
}

/// A PARTITION IS A SUBSET (CLOUD-2253). `--partition hash:k/n` runs one shard
/// of the suite, which keeps no receipt, so it is selection like a filterset,
/// through the task or bare, in either spelling. Fails by: `--partition` read
/// only as an option taking a value, so a sharded run read as the whole suite.
#[test]
fn a_partitioned_run_is_selection_not_the_stage() {
    none_refused(&[
        ("mise run test:filter -- --partition hash:3/4", true),
        ("mise run test:filter -- --partition=hash:3/4", true),
        ("cargo nextest run --workspace --partition hash:1/2", true),
        ("cargo nextest run --workspace --partition=hash:1/2", true),
        (
            "mise exec -- cargo nextest run --workspace --partition hash:1/2",
            true,
        ),
        (
            "mise exec -- cargo nextest run --workspace --partition=hash:1/2",
            true,
        ),
    ]);
}

/// A landing is the one way a stage is meant to run.
#[test]
fn a_backgrounded_land_is_allowed() {
    none_refused(&[("mise run land", true)]);
}

/// Development forms: a filtered run, another verb, and a file that happens to
/// be named after a stage.
#[test]
fn the_development_forms_stay_allowed() {
    none_refused(&[
        (
            "mise exec -- cargo nextest run -p batten --no-fail-fast -E 'test(/forced_push/)'",
            true,
        ),
        ("cargo nextest run -E 'test(/land_stage/)'", true),
        ("cargo nextest run -p batten forced_push", true),
        ("cargo nextest run -p batten -- forced_push", true),
        ("cargo test -p batten forced_push", true),
        // A help request runs no case.
        ("mise exec -- cargo nextest run --help", true),
        ("cargo test --help", true),
        // One `--test <target>` selects that target.
        ("mise exec -- cargo nextest run -p batten --test it", true),
        ("mise exec -- cargo test --test=it", true),
        ("batten check --rule x", false),
        ("cat enforce", false),
        ("grep -n enforce batten.toml", false),
        ("echo 'batten enforce'", false),
        ("bash -c 'echo batten enforce'", false),
        // Another target or profile than any step's is development.
        ("mise exec -- cargo check -p batten", true),
        ("mise exec -- cargo build --release -p batten", true),
        ("mise exec -- cargo fmt --all", true),
        // The program through its own step writes the receipt the lap hits.
        (
            "mise exec -- cargo run -q -p batten -- step run lint:clippy -- cargo clippy --all-targets",
            true,
        ),
        // Tasks that reach no stage program are not refused for sitting in
        // `verify`'s graph: the classification is by what a task runs.
        ("mise run lint:clippy", true),
        ("mise run policy-test", true),
        ("mise run test:config-schema", true),
    ]);
}

/// A formatter that rewrites files is a fix, not a second run of the step
/// that checks them: the `cargo-fmt` step runs `rustfmt --check`, and a hand
/// `rustfmt` without it was refused as `gate run twice` three times on #1276
/// (6 Dec), leaving a session to apply the diff by hand. Its `--check` run by
/// hand is still the step.
///
/// THROUGH THE MODULE'S OWN CASES, run over the module alone: whether a lap
/// lists the formatter's step among `step-programs` depends on its receipts at
/// that moment, so a hook-path case would pass with the repair or without it.
/// `test_a_formatter_that_rewrites_is_not_its_check` and
/// `test_the_formatters_check_run_by_hand_is_the_step` decide it either way.
///
/// Fails by: `fix-reads-as-check`, which matches the hand program to the step
/// whatever `--check` says.
#[test]
fn a_formatter_that_rewrites_is_not_its_check() {
    // The suite's template repository, never a hand-rolled `git init`
    // (`policy/fixture-forks.rego`, CLOUD-1419).
    let repo = common::scratch_repo("land-stage-direct-module-alone");
    common::write(
        &repo,
        "land-stage-direct.rego",
        &common::policy_module("land-stage-direct.rego"),
    );
    common::write(&repo, "batten.toml", LAND_STAGE_DIRECT_ALONE);
    common::git_in(&repo, &["add", "-A"]);
    let mut command = common::batten();
    command.current_dir(&repo).args(["policy", "test"]);
    let tested = command.streamed_output().expect("run batten policy test");
    assert!(
        tested.status.success(),
        "the module's own cases pass: {}{}",
        common::stdout(&tested),
        common::stderr(&tested)
    );
}

/// `land-stage-direct.rego` registered alone, with its class, for a fixture
/// that runs the module's own cases and nothing else's.
const LAND_STAGE_DIRECT_ALONE: &str = r#"version = 1

[[rule]]
id = "gate run twice"
kind = "policy"
scope = "mediated_call"
module = "land-stage-direct.rego"
severity = "deny"

[[verdict]]
id = "gate run twice"
gloss = "a fixture copy of the shipped class"
class = "A fixture copy; the registry's own row is in batten.toml."

[[verdict.route]]
id = "task run first"
kind = "document"
target = "land-stage-direct.rego"
"#;

/// One `#[test]` per table index, and `SLOTS`, how many there are: a table
/// row with no slot is caught by the table's own case comparing the two.
macro_rules! spelled {
    ($body:path; $($slot:ident $index:literal),* $(,)?) => {
        pub(super) const SLOTS: usize = [$($index),*].len();
        $(
            #[test]
            fn $slot() {
                $body($index);
            }
        )*
    };
}
use spelled;
