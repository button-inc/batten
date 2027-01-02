//! Vendored preset bundles (CLOUD-836): compiled into the binary, enabled by
//! name, and indistinguishable from an in-repo predicate once they deny.
//!
//! Batten shipped no default policy at all, which is the anomaly rather than the
//! discipline — Conftest ships OCI bundles, Semgrep `p/default`, `ESLint`'s
//! `recommended`, Clippy its lint groups. The non-negotiable that looks
//! like it forbids this argues *for* it: a preset is prior art shipped as data,
//! which is the opposite of expanding the core.
//!
//! This is not the OCI distribution CLOUD-129 rejected. That verdict was about
//! remote policy fetch being a supply-chain surface and it is intact: no
//! network, no registry, no trust-on-first-use, just `include_str!` at build
//! time.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use batten::preset::ManifestExt as _;
use batten::preset::PresetModuleExt as _;
use std::fs;
use std::path::PathBuf;

use crate::common;

use batten::config_model::Rule;
use batten::facts::Look;
use batten::policy;

/// The provider a preset's modules read at `scope`, spelled as a row's own
/// `provider` value — or `None` where they read none (CLOUD-1625).
///
/// DERIVED FROM THE MANIFEST, never a literal. A preset whose modules at a scope
/// read a CI provider is refused where the row declares none, and asking the
/// manifest is what keeps these cases honest as presets change: a provider added
/// to a module later is covered here without editing a test, where a literal
/// would have to be found and updated.
fn provider_at(preset: &str, scope: batten::preset_catalog::RuleScope) -> Option<&'static str> {
    // `None` for a preset that does not ship, rather than a panic: one case here
    // names an unknown preset ON PURPOSE and asserts the LOADER refuses it. A
    // helper that failed first would move that refusal into the harness and stop
    // the case testing the mechanism it was written for.
    batten::preset_catalog::find(preset)?
        .providers_at(scope)
        .into_iter()
        .find(|reads| *reads != "no provider")
}

/// A mediated-call row enabling a vendored preset by name.
fn preset_row(id: &str, preset: &str) -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": id,
        "kind": "policy",
        "scope": "mediated_call",
        "preset": preset,
        "provider": provider_at(preset, batten::preset_catalog::RuleScope::MediatedCall),
        "severity": "deny",
    }))
    .expect("a preset row the loader accepts")
}

/// The mediated-call document, for a fixture command that carries no shell list.
///
/// **`segments` is present because the ENGINE always emits it** (CLOUD-857).
/// `hook::call_document` projects `hook::segments` on every mediated call, so a
/// fixture omitting the key would hand the predicate a shape the boundary never
/// produces — CLOUD-845's defect, in the direction that makes a real deny look
/// like a clean call.
///
/// **`programs` is present for the same reason, and since CLOUD-1382 it is the
/// key the presets actually read.** `segment.words[0]` is the first WORD of a
/// segment, which six shell constructs occupy in their own right, so a preset
/// anchoring a PROGRAM there was one keystroke from silence; they anchor on
/// `programs[_].name` and read `programs[_].arguments` now. A fixture supplying
/// only `segments` hands those predicates nothing at all — which is exactly the
/// direction that makes a real deny look like a clean call, so it is written
/// here rather than left to be discovered.
///
/// The whitespace split here is NOT a second tokenizer and must not grow into
/// one: every command below is a single unquoted element with the program in
/// first position, no wrapper and no grammar token, where splitting on spaces
/// and `hook::segments` agree by inspection. Anything with a quote, a list
/// operator, a wrapper or a token before the program belongs in
/// `crates/batten/tests/it/preset_segments.rs`, which drives the real projection
/// through the compiled binary over a real envelope — the tier
/// `rules/policy-modules.md` says a `with input as` case cannot stand in
/// for, and the one that caught CLOUD-1382's six bypasses.
fn call(command: &str) -> String {
    let words: Vec<&str> = command.split_whitespace().collect();
    assert!(
        !command.contains('"') && !command.contains('\''),
        "a quoted fixture needs the real projection: use tests/preset_segments.rs"
    );
    let program = words.first().copied().unwrap_or_default();
    // A FIXTURE GUARD, NOT A PROGRAM RESOLVER, and the difference is what makes
    // the short list below tolerable where §"There is one parser" would refuse
    // it. `hook::effective_program` is the one authority on what a call's
    // program is; this only refuses to ACCEPT a fixture whose first word plainly
    // is not it, and its failure mode is a test that declines a fixture — never
    // a gate that decides wrongly. Anything it refuses has a home:
    // `crates/batten/tests/it/preset_segments.rs` runs the real projection.
    assert!(
        program
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
            && !matches!(
                program,
                "" | "time" | "command" | "env" | "nohup" | "sudo" | "xargs" | "timeout" | "mise"
            ),
        "a fixture whose first word is not plainly the program needs the real \
         projection: use tests/preset_segments.rs"
    );
    // The projected subcommand (CLOUD-2354), by the same fixture-guard rule: the
    // first argument is it, and a fixture with an option before it is refused
    // rather than parsed, because the engine's option table is the one parser.
    let tabled = matches!(program, "git" | "gh");
    let first = words.get(1).copied();
    assert!(
        !tabled || first.is_none_or(|word| !word.starts_with('-')),
        "a fixture with a global option needs the real projection: use tests/preset_segments.rs"
    );
    let (subcommand, global_options) = if tabled {
        (
            batten_facts::json::json!(first),
            batten_facts::json::json!([]),
        )
    } else {
        (
            batten_facts::json::Value::Null,
            batten_facts::json::Value::Null,
        )
    };
    batten_facts::json::json!({"call": {
        "command": command,
        "segments": [{"words": words, "raw": command, "terminator": null}],
        "programs": [{
            "program": program,
            "name": program,
            "arguments": &words[1..],
            "mediated": false,
            "subcommand": subcommand,
            "global-options": global_options,
        }],
        "operation": "run",
        "event": "pre_tool",
    }})
    .to_string()
}

fn scratch(name: &str) -> PathBuf {
    let dir =
        crate::common::outside_tmp().join(format!("batten-preset-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

/// The surface each shipped preset's modules actually decide over.
///
/// **A table rather than a derivation, because nothing derives it** (CLOUD-1279).
/// A preset ships modules and a `[[rule]]` row picks the scope, so the pairing
/// lives in whichever consumer enables the bundle — and a preset absent from this
/// table is one nobody stated a surface for, which is precisely the state that
/// lets a wrong-surface key hide.
///
/// Each entry lists every surface the preset is enabled at, `true` for the tree:
/// `shell-hygiene` decides over both (CLOUD-2335), its tree arms at `verify` and
/// its write arm on the mediated call, and each row compiles only its own.
const PRESET_SCOPES: &[(&str, &[bool])] = &[
    ("commit-hygiene", &[false]),
    ("trunk-based", &[false]),
    ("lease-asserted", &[false]),
    ("linear-history", &[false]),
    ("rust", &[true]),
    ("rust-quality", &[true]),
    ("doctrine", &[true, false]),
    ("red-head", &[false]),
    ("git", &[false]),
    ("shell-hygiene", &[true, false]),
    ("pinned-toolchain", &[false]),
    ("mise", &[false]),
    ("ci-hygiene", &[true]),
    ("landing-loop", &[true]),
    ("claude-code-cloud", &[false]),
    ("claude-code-plan", &[false]),
    ("claude-code-dispatch", &[false]),
    // CLOUD-2965: enabled at `mediated_call` by `dispatch row unready`.
    ("claude-code-dispatch-ready", &[false]),
    // CLOUD-3140: enabled at `mediated_call` by `check run missing`.
    ("claude-code-dispatch-archive", &[false]),
    ("claude-code-state", &[false]),
    ("ci-signal", &[true]),
    ("supply-chain", &[true]),
    ("tracker-hygiene", &[true]),
    ("release-hygiene", &[true]),
    ("engine-hygiene", &[true]),
    ("rego-hygiene", &[true]),
    ("check-verdict", &[true]),
];

/// A row enabling `name` at each scope it is really enabled with.
///
/// Every table-wide loop below goes through this rather than through
/// [`preset_row`], and that is the whole of CLOUD-1279's test half. Fabricating
/// `mediated_call` for all of them — which is what those loops used to do, so one
/// loop could cover the table — early-returned the tree arm of
/// `check_tree_paths_are_emittable`, so a tree module reading a key the engine
/// never emits passed every tier it had. The loops still cover the table; they
/// just stop inventing the surface while doing it.
fn rows_at_real_scopes(id: &str, name: &str) -> Vec<Rule> {
    let (_, surfaces) = PRESET_SCOPES
        .iter()
        .find(|(preset, _)| *preset == name)
        .unwrap_or_else(|| {
            panic!("the preset `{name}` ships and PRESET_SCOPES does not say which surface it decides over")
        });
    surfaces
        .iter()
        .map(|is_tree| {
            if *is_tree {
                tree_preset_row(id, name)
            } else {
                preset_row(id, name)
            }
        })
        .collect()
}

/// (a) A preset predicate denies on a violating call and is green on a clean
/// one.
///
/// Both halves, because the first alone passes on a preset that denies
/// unconditionally — which is not a gate.
#[test]
fn a_preset_predicate_denies_and_is_green_by_turns() {
    let root = scratch("denies");
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[preset_row("trunk", "trunk-based")],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("a vendored preset loads");

    let Look::Is(violations) = policy::deny(&bundles[0], &call("git push --force origin topic"))
    else {
        panic!("the preset answered");
    };
    assert_eq!(violations.len(), 1, "the practice-level predicate fired");
    assert_eq!(
        bundles[0].attribute(&violations[0]),
        "trunk push forced",
        "a preset finding names ITS OWN predicate id — never `preset` as a \
         category, and never the enabling row"
    );

    // `--force-with-lease` is the sanctioned form and is deliberately not
    // matched: a preset that banned both would push its consumers toward the
    // bypass rather than toward the safer flag.
    assert_eq!(
        policy::deny(
            &bundles[0],
            &call("git push --force-with-lease origin topic")
        ),
        Look::Is(Vec::new()),
        "the safer flag is not the thing being refused"
    );
    assert_eq!(
        policy::deny(&bundles[0], &call("git push origin topic")),
        Look::Is(Vec::new()),
        "and an ordinary push is silent"
    );
}

/// The second shipped preset, so the table is exercised rather than one row of
/// it.
#[test]
fn the_commit_hygiene_preset_decides_both_ways() {
    let root = scratch("hygiene");
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[preset_row("hygiene", "commit-hygiene")],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("the preset loads");

    let Look::Is(violations) = policy::deny(&bundles[0], &call("git commit --allow-empty -m x"))
    else {
        panic!("the preset answered");
    };
    assert_eq!(bundles[0].attribute(&violations[0]), "commit ship empty");
    assert_eq!(
        policy::deny(&bundles[0], &call("git commit -m x")),
        Look::Is(Vec::new())
    );
}

/// The task-runner preset decides all three ways, over the receipt (CLOUD-946).
///
/// **The refusal names the TASK**, which is the affordance a guard over the
/// program alone cannot give, and the third arm is the one that must never read
/// as allow-by-emptiness: an unanswerable receipt is `null`, and the schema's own
/// words are that "a guard comparing against an empty table would permit every
/// substitution it exists to refuse".
///
/// The mediated arm is the anti-vacuity mirror: without it a module that refused
/// nothing at all would satisfy the negatives here and prove nothing.
#[test]
fn the_mise_preset_names_the_task_and_fails_open_on_a_stale_receipt() {
    let root = scratch("mise");
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[preset_row("mise", "mise")],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("the preset loads");

    // A receipt naming one task, and a call reaching that task's own program.
    let receipted = |mediated: bool| {
        batten_facts::json::json!({
            "facts": {"tasks": {"a-task": ["a-program", "--flag"]}},
            "call": {
                "command": "a-program --flag",
                "segments": [{"words": ["a-program", "--flag"], "raw": "a-program --flag", "terminator": null}],
                // EVERY FIELD THE ENGINE EMITS, because the predicate compares
                // the whole argv against `program` and `arguments` rather than
                // matching `name` alone. This envelope is hand-written, so it can
                // drift from the projection — and it did: the fixture kept the
                // shape the predicate read before it was corrected to a whole-argv
                // match, so `reaches` went undefined, the module refused nothing,
                // and the case failed on an empty `violations` rather than on a
                // wrong verdict. `name` is the basename and `program` is the
                // spelling as reached, which is why both are here and why the
                // predicate reads the second.
                "programs": [{
                    "name": "a-program",
                    "program": "a-program",
                    "arguments": ["--flag"],
                    "mediated": mediated,
                }],
                "operation": "run",
                "event": "pre_tool",
            },
        })
        .to_string()
    };

    let Look::Is(violations) = policy::deny(&bundles[0], &receipted(false)) else {
        panic!("the preset answered");
    };
    assert_eq!(
        bundles[0].attribute(&violations[0]),
        "task reach loose",
        "a direct call of a receipted task's program is refused"
    );

    assert_eq!(
        policy::deny(&bundles[0], &receipted(true)),
        Look::Is(Vec::new()),
        "the same program reached through the runner is allowed — the anti-vacuity mirror"
    );

    // COULD-NOT-LOOK, never allow-by-emptiness: a stale, tampered or unwritten
    // receipt makes the whole fact null, and nothing is judged.
    let stale = batten_facts::json::json!({
        "facts": {"tasks": null},
        "call": {
            "command": "a-program --flag",
            "segments": [{"words": ["a-program", "--flag"], "raw": "a-program --flag", "terminator": null}],
            "programs": [{"name": "a-program", "mediated": false}],
            "operation": "run",
            "event": "pre_tool",
        },
    })
    .to_string();
    assert_eq!(
        policy::deny(&bundles[0], &stale),
        Look::Is(Vec::new()),
        "an unanswerable receipt refuses nothing rather than refusing the project"
    );
}

/// (b) An unknown preset name is refused at load, not ignored.
///
/// A consumer who typed `trunk-basd` should be told, not quietly gated by
/// nothing — which is the failure a silent no-op produces and the reason this is
/// exit `1` rather than a skip.
#[test]
fn an_unknown_preset_name_is_refused_at_load() {
    let root = scratch("unknown");
    let err = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[preset_row("typo", "trunk-basd")],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("a name this binary does not ship");
    let text = format!("{err}");
    assert!(
        text.contains("trunk-basd"),
        "names what was asked for: {text}"
    );
    assert!(
        text.contains("trunk-based"),
        "and what IS available, so the fix is in the message: {text}"
    );
}

/// (e) Presets are opt-in, asserted — so this cannot quietly become default-on.
#[test]
fn enabling_no_preset_yields_no_preset_predicates() {
    let root = scratch("opt-in");
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("no rows, no bundles");
    assert!(
        bundles.is_empty(),
        "a consumer who enables nothing gets nothing, which is what keeps this \
         clear of §8 entirely"
    );
}

/// (d) A preset id colliding with an in-repo id is refused at load.
///
/// Exercised across the vendored/in-repo boundary specifically: bundles are
/// isolated as ENGINES and still visible to each other for id claims, and that
/// difference is the design — a preset cannot supply a helper to a consumer's
/// module, and cannot silently shadow one of its predicate ids either.
#[test]
fn a_preset_id_colliding_with_an_in_repo_id_is_refused_at_load() {
    let root = scratch("collision");
    // An in-repo module claiming the preset's own id.
    fs::write(
        root.join("mine.rego"),
        "package batten\nimport rego.v1\nrules contains \"trunk push forced\"\n",
    )
    .expect("write module");
    let mine: Rule = batten_facts::json::from_value(batten_facts::json::json!({
        "id": "mine",
        "kind": "policy",
        "scope": "mediated_call",
        "module": "mine.rego",
        "severity": "deny",
    }))
    .expect("an in-repo row");

    let err = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[preset_row("trunk", "trunk-based"), mine],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("one id, two publishers across the boundary");
    let text = format!("{err}");
    assert!(text.contains("trunk push forced"), "names the id: {text}");
    assert!(
        text.contains("mine.rego") && text.contains("trunk-based"),
        "and BOTH sides, one of which is vendored: {text}"
    );
}

/// **Non-negotiable rule 1 over presets — the load-bearing case.**
///
/// A preset is the most inviting place in the crate to vendor a consumer's
/// gates, because a preset genuinely *is* policy-as-data and the boundary
/// between "generic" and "ours" is a judgement the compiler cannot make.
///
/// The mechanism is not a new gate, and that is the finding rather than a
/// shortcut: `batten.toml`'s rule-1 `forbid` rows glob `crates/**`, so every
/// embedded preset source is ALREADY scanned on every gate invocation. Adding a
/// second scanner over the same paths with the same patterns would be the
/// two-authorities-that-drift shape `mise-tasks/rules-drift.sh` exists to warn
/// about — and the patterns themselves cannot be restated in this crate anyway,
/// since naming them here is the violation.
///
/// So this asserts the COVERAGE — that the preset sources are inside the glob
/// those rows use — which turns "rule 1 reaches presets" from an assumption into
/// a fact. Fails by: moving the presets outside `crates/`, which is the only way
/// the existing rows could stop seeing them.
#[test]
fn presets_are_inside_the_rule_one_glob() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let presets = manifest.join("src/policy/presets");
    assert!(
        presets.is_dir(),
        "the embedded preset sources live where the rule-1 rows can see them"
    );

    let repo_root = manifest
        .parent()
        .and_then(std::path::Path::parent)
        .expect("the workspace root");
    let relative = presets
        .strip_prefix(repo_root)
        .expect("presets sit under the workspace root");

    // BY PATH COMPONENT, never by string prefix. `Path::join` keeps the
    // separator it was handed, so on Windows this reads
    // `crates\batten\src/policy/presets` — mixed — and `starts_with("crates/")`
    // is false for a directory that is plainly under `crates`. Measured: this
    // assertion was written as a string test and went red on the `windows` job
    // while passing everywhere else, which is a test asserting a property of the
    // host's separator rather than of the tree.
    let first = relative
        .components()
        .next()
        .and_then(|component| component.as_os_str().to_str());
    // Rendered with `/` for the message, so the pointer reads the same on every
    // host — §6's byte-stability applied to a failure message.
    let shown = relative
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .collect::<Vec<_>>()
        .join("/");
    assert_eq!(
        first,
        Some("crates"),
        "the rule-1 rows glob `crates/**`; presets at `{shown}` would be \
         outside it, and rule 1 over presets would be prose again"
    );

    // And that the rows are still there globbing it. A test asserting only the
    // path would pass on a config that had dropped the rows entirely.
    let authority = batten::fsio::stream::source_text(repo_root.join("batten.toml"))
        .expect("read the authority");
    assert!(
        authority.contains("glob = \"crates/**\""),
        "the authority no longer carries a `crates/**` rule-1 row, so nothing \
         scans the preset sources"
    );
}

/// Every vendored preset's own suite is green (CLOUD-835).
///
/// **The mechanism half of the preset tests, and without it they are prose.** A
/// `test_` rule in a shipped module that nothing runs is a comment that happens
/// to parse: it can rot to red, or to vacuous, and the first reader to find out
/// is a consumer who enabled the preset. This is what runs them, in the suite
/// that already owns "the shipped presets are correct".
///
/// It asserts all four terms rather than only the failures, and the last two are
/// the ones that would rot silently: a preset whose predicate nothing exercises
/// still passes every test it has, and a preset that lost its tests entirely
/// still loads and denies. Both are green to a failure count and neither is
/// green here.
#[test]
fn every_shipped_preset_passes_its_own_suite() {
    // THE PREDICATE OVER SYNTHETIC TERMS, THE CATALOG IN `tree-gates`
    // (CLOUD-2904): running all 25 shipped suites was 1.8 s solo, ~70 ms a
    // preset. Every shipped preset is held to [`suite_problems`] by
    // `suites_over_the_tree`, and the three presets whose `#MUTANT` rows need a
    // killer the sweep runs keep one case each in `suite_of`.
    let names = batten::config_model::preset_names();
    assert!(!names.is_empty(), "the binary ships at least one preset");
    let green = Terms {
        published: 1,
        passed: 1,
        failed: Vec::new(),
        unexercised: Vec::new(),
        untested: Vec::new(),
    };
    assert_eq!(suite_problems("green", &green), Vec::<String>::new());
    let rotten = |change: fn(&mut Terms), term: &str| {
        let mut terms = green.clone();
        change(&mut terms);
        let problems = suite_problems("rotten", &terms);
        assert!(
            problems.len() == 1 && problems[0].contains(term),
            "{term}: {problems:?}"
        );
    };
    rotten(|terms| terms.published = 0, "publishes no rule id");
    rotten(|terms| terms.passed = 0, "passes no test");
    rotten(|terms| terms.failed = vec!["test_x".to_owned()], "fails");
    rotten(
        |terms| terms.unexercised = vec!["x".to_owned()],
        "which no test makes fire",
    );
    rotten(
        |terms| terms.untested = vec!["x.rego".to_owned()],
        "with no test at all",
    );
}

/// The four terms of a preset's suite, and how many ids it publishes.
#[derive(Clone)]
struct Terms {
    published: usize,
    passed: usize,
    failed: Vec<String>,
    unexercised: Vec<String>,
    untested: Vec<String>,
}

/// Every term a green preset suite must hold, each one a problem when it does
/// not. All four rather than only the failures: a preset whose predicate
/// nothing exercises still passes every test it has, and a preset that lost
/// its tests entirely still loads and denies.
fn suite_problems(name: &str, terms: &Terms) -> Vec<String> {
    let mut problems = Vec::new();
    // A preset that published nothing would load clean and be unwaivable and
    // unattributable — a vendored gate nobody could name.
    if terms.published == 0 {
        problems.push(format!(
            "the preset `{name}` publishes no rule id, so nothing it denies could be waived or attributed"
        ));
    }
    if terms.passed == 0 {
        problems.push(format!(
            "the preset `{name}` passes no test, so nothing about it is established"
        ));
    }
    if !terms.failed.is_empty() {
        problems.push(format!("the preset `{name}` fails {:?}", terms.failed));
    }
    if !terms.unexercised.is_empty() {
        problems.push(format!(
            "the preset `{name}` publishes {:?}, which no test makes fire",
            terms.unexercised
        ));
    }
    if !terms.untested.is_empty() {
        problems.push(format!(
            "the preset `{name}` ships {:?} with no test at all",
            terms.untested
        ));
    }
    problems
}

/// Load `name` at each real scope and run its own suite: every problem.
///
/// NOT MEDIATED HERE, and the reason is this loop's own bound rather than a
/// gap (CLOUD-857). `preset_row` fabricates a `mediated_call` scope for EVERY
/// preset so one loop can load them all — but `shell spelling wrong` is
/// enabled `scope = "tree"` in this repository and its three modules decide
/// over files, not commands. The term is asserted where the scope is real:
/// `policy_test_suite.rs` states it per scope directly, and `mise run
/// policy-test` over the committed `batten.toml` decides it for the rows this
/// repository actually enables.
fn preset_suite_problems(root: &std::path::Path, name: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for row in rows_at_real_scopes("row", name) {
        // The valid name set is derived from the embedded set, never
        // hand-maintained: an advertised name that does not load at its own
        // scope fails here (CLOUD-1269/1279).
        let bundles = policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::disk::Disk,
            ),
            root,
            &[row],
            policy::Vocabulary::EMPTY,
            policy::ModuleChecks::Run,
            None,
        )
        .unwrap_or_else(|err| {
            panic!("the advertised preset `{name}` does not load at its own scope: {err}")
        });
        let Look::Is(suite) = policy::test(
            &batten_facts::unit_store::OnDisk,
            &bundles[0],
            "{}",
            false,
            None,
        )
        .expect("the suite runs") else {
            panic!("the preset `{name}` has a suite that could not run at all");
        };
        let debug =
            |items: &[_]| -> Vec<String> { items.iter().map(|item| format!("{item:?}")).collect() };
        problems.extend(suite_problems(
            name,
            &Terms {
                published: bundles[0].declared().len(),
                passed: suite.passed.len(),
                failed: debug(&suite.failed),
                unexercised: suite.unexercised.clone(),
                untested: suite.untested_modules.clone(),
            },
        ));
    }
    problems
}

/// Every shipped preset's own suite holds [`suite_problems`], at every real
/// scope it is enabled with. Run by `tree-gates`.
#[test]
#[ignore = "a catalog sweep: run by the `tree-gates` step"]
fn suites_over_the_tree() {
    let root = scratch("suites");
    let problems: Vec<String> = batten::config_model::preset_names()
        .iter()
        .flat_map(|name| preset_suite_problems(&root, name))
        .collect();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The presets whose `#MUTANT` rows name a killer: the mutation sweep runs no
/// ignored case, so each keeps its own suite in the default run.
mod suite_of {
    fn holds(name: &str) {
        let root = super::scratch(&format!("suite-of-{name}"));
        let problems = super::preset_suite_problems(&root, name);
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn pinned_toolchain() {
        holds("pinned-toolchain");
    }

    #[test]
    fn mise() {
        holds("mise");
    }

    #[test]
    fn shell_hygiene() {
        holds("shell-hygiene");
    }
}

/// A tree-scoped row enabling a vendored preset by name.
///
/// The sibling of [`preset_row`], and separate rather than parameterised because
/// the two surfaces are different shapes: a tree row's bundle reads
/// `input.tree.*` and a mediated row's reads `input.call.*` / `input.facts.*`,
/// and a helper that took the scope as an argument would invite one fixture to
/// be pointed at both.
fn tree_preset_row(id: &str, preset: &str) -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": id,
        "kind": "policy",
        "scope": "tree",
        "preset": preset,
        "provider": provider_at(preset, batten::preset_catalog::RuleScope::Tree),
        "severity": "deny",
    }))
    .expect("a tree preset row the loader accepts")
}

/// The one bundle a preset row compiles, loaded with the EMPTY vocabulary.
///
/// `Vocabulary::EMPTY` is how `patterns: &[]` is spelled here, and it is the
/// whole point of this tier rather than a convenience: it proves the bundle
/// loads and decides for a consumer who wrote no `[[pattern]]` and no
/// `[[verdict]]` row at all. A harness that declared the ids would supply input
/// no consumer supplies, and the deny cases would then pass for the wrong reason
/// — which is how CLOUD-1161's `job spelling wrong` shipped two dead predicates under a
/// green `batten policy test` reporting 330 passed.
fn loaded(name: &str, row: Rule) -> policy::Bundle {
    let root = scratch(name);
    let mut bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[row],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("a vendored preset loads for a consumer with no vocabulary of its own");
    bundles.remove(0)
}

/// The findings a bundle reports over one document, or a panic if it could not
/// answer at all.
fn decided(bundle: &policy::Bundle, document: &str) -> Vec<policy::Violation> {
    let Look::Is(violations) = policy::deny(bundle, document) else {
        panic!("the preset answered");
    };
    violations
}

/// (CLOUD-843) `ci-signal` decides each of its two families for a consumer with no
/// vocabulary of its own, is green over the ideal window of each, and is silent
/// where its producer never ran — so enabling the one row judges only the families
/// a consumer actually produces.
#[test]
fn the_ci_signal_preset_decides_both_families_and_is_silent_without_them() {
    let bundle = loaded("ci-signal", tree_preset_row("signal", "ci-signal"));
    let verdicts = |found: &[policy::Violation]| -> Vec<String> {
        let mut ids: Vec<String> = found.iter().map(|v| v.verdict.clone()).collect();
        ids.sort();
        ids
    };
    let lane = |landings: u32, graded: u32, ff_refused: u32| {
        format!(
            r#"{{"tree":{{"records":{{"land-divergence":["window\tsince=2026-08-12T00:00:00Z\tlandings={landings}\tgraded={graded}\tgreen={graded}\tred=0\tcancelled=0\tcancel_p50=0\tpeak_concurrency=1\tqueue_p90=0\tqueue_job_p90=0\tretries=0\tff_refused={ff_refused}\tff_success={landings}\tunreadable=0"]}}}}}}"#
        )
    };
    let job = |nonverdicts: usize| {
        let mut lines: Vec<String> = (0..nonverdicts)
            .map(|n| format!("nonverdict\trun={n}\tjob=j{n}\tstep=Set up job"))
            .collect();
        lines.push(format!(
            "window\truns=10\tfailed_jobs={nonverdicts}\tnonverdict={nonverdicts}\tverdict=0\tunreadable=0"
        ));
        format!(
            r#"{{"tree":{{"records":{{"nonverdict":{}}}}}}}"#,
            batten_facts::json::to_string(&lines).expect("lines")
        )
    };

    assert!(
        decided(&bundle, &lane(1, 1, 0)).is_empty(),
        "one matrix per landing is linear"
    );
    assert_eq!(
        verdicts(&decided(&bundle, &lane(1, 3, 1))),
        vec!["branch reach stale", "lane count spent"]
    );
    assert!(
        decided(&bundle, &job(2)).is_empty(),
        "two is inside the budget"
    );
    assert_eq!(
        verdicts(&decided(&bundle, &job(3))),
        vec!["job answer missing"; 3],
        "one finding per job over the budget"
    );
    assert!(
        decided(&bundle, r#"{"tree":{"records":{}}}"#).is_empty(),
        "no producer ran, so nothing is judged"
    );
}

/// (CLOUD-843) `supply-chain` refuses a vacuous binary inventory and one naming a
/// crate no lockfile declares, is green over a subset, and judges no family of
/// another shape — for a consumer with no vocabulary of its own.
#[test]
fn the_supply_chain_preset_refuses_a_vacuous_or_foreign_binary_inventory() {
    let bundle = loaded("supply-chain", tree_preset_row("inventory", "supply-chain"));
    let tree = |crates: &[&str], extra: &str| {
        let mut lines = vec![String::from("asset\ttool-v1.0.0-x.spdx.json")];
        lines.extend(crates.iter().map(|c| format!("crate\t{c}")));
        format!(
            r#"{{"tree":{{"records":{{"scan":{}{extra}}},"lines":{{"deps.lock":["[[package]]","name = \"alpha\"","version = \"1.0.0\"","","[[package]]","name = \"beta\"","version = \"2.0.0\"","","[[package]]","name = \"gamma\"","version = \"3.0.0\""]}}}}}}"#,
            batten_facts::json::to_string(&lines).expect("lines")
        )
    };
    let verdicts = |found: &[policy::Violation]| -> Vec<String> {
        found.iter().map(|v| v.verdict.clone()).collect()
    };

    let subset = decided(&bundle, &tree(&["alpha 1.0.0", "beta 2.0.0"], ""));
    assert!(
        subset.is_empty(),
        "a subset of the lockfile passes: {subset:?}"
    );

    let one = decided(&bundle, &tree(&["alpha 1.0.0"], ""));
    assert_eq!(
        verdicts(&one),
        vec!["cargo list empty"],
        "one crate is vacuous"
    );

    let foreign = decided(&bundle, &tree(&["alpha 1.0.0", "delta 4.0.0"], ""));
    assert_eq!(verdicts(&foreign), vec!["cargo list wrong"]);

    // A release's asset list is not an inventory: many assets, no crate.
    let other = decided(
        &bundle,
        &tree(
            &["alpha 1.0.0", "beta 2.0.0"],
            r#","release":["asset\ta.tar.gz","asset\tb.tar.gz"]"#,
        ),
    );
    assert!(
        other.is_empty(),
        "another family's shape is not judged: {other:?}"
    );
}

/// (CLOUD-843) `ci-signal`'s timeout arm decides for a consumer with no
/// vocabulary of its own: its workflow lives outside the provider's usual
/// directory, it declares no `[[pattern]]` row, and a slack budget is still read
/// off its own lines and reported — while a correct one is clean, and a tree
/// whose producer never ran is silent.
#[test]
fn the_ci_signal_preset_reads_a_budget_off_the_consumers_own_lines() {
    let bundle = loaded("ci-signal-drift", tree_preset_row("signal", "ci-signal"));
    let legs: Vec<String> = (0..5)
        .map(|_| {
            String::from(
                "row\t{\"conclusion\":\"success\",\"name\":\"build (x86)\",\"run\":3,\"seconds\":120}",
            )
        })
        .chain(std::iter::once(String::from(
            "window\tstate=whole\tread=5\tkept=5\tmembers=1\ttruncated=0",
        )))
        .collect();
    let document = |declared: u32| {
        batten_facts::json::json!({"tree": {
            "lines": {"ci/pipeline.yml": [
                "name: pipeline",
                "jobs:",
                "  build:",
                format!("    timeout-minutes: {declared} # budget: p95=120s x3"),
            ]},
            "records": {
                "drift-runs": [
                    "row\t{\"id\":3,\"path\":\"ci/pipeline.yml\"}",
                    "window\tstate=whole\tread=1\tkept=1\tmembers=1\ttruncated=0",
                ],
                "drift-jobs": &legs,
            },
        }})
        .to_string()
    };
    assert!(
        decided(&bundle, &document(6)).is_empty(),
        "five 120s legs justify exactly 6 minutes"
    );
    let slack = decided(&bundle, &document(12));
    assert_eq!(slack.len(), 1, "one finding for one slack budget");
    assert_eq!(bundle.attribute(&slack[0]), "bound pin loose");
    assert!(
        decided(&bundle, r#"{"tree":{"records":{},"lines":{}}}"#).is_empty(),
        "no producer ran, so nothing is judged"
    );
}

/// (CLOUD-1269) `head grade twice` refuses a judged commit and is
/// silent on one nothing has looked at.
///
/// Both halves, because the first alone passes on a preset that refuses
/// unconditionally — which is not a gate (CLOUD-418).
#[test]
fn the_landing_loop_preset_refuses_a_regrade_and_is_green_by_turns() {
    let bundle = loaded("landing-loop", tree_preset_row("landing", "landing-loop"));

    let judged = decided(
        &bundle,
        r#"{"tree":{"forge":{"1111111":{"final":"success"}}}}"#,
    );
    assert_eq!(judged.len(), 1, "a commit the forge already judged");
    assert_eq!(
        bundle.attribute(&judged[0]),
        "head grade twice",
        "a preset finding names ITS OWN predicate id — never `preset` as a \
         category, and never the enabling row"
    );

    // THE ANTI-VACUITY MIRROR, and then the two states that are not verdicts.
    assert!(
        decided(&bundle, r#"{"tree":{"forge":{}}}"#).is_empty(),
        "a commit with no record has not been judged, so there is nothing to refuse"
    );
    assert!(
        decided(&bundle, r#"{"tree":{"forge":{"1111111":{}}}}"#).is_empty(),
        "judged and silent is not judged: the forge looked and recorded nothing"
    );
    assert!(
        decided(&bundle, r#"{"tree":{"forge":null}}"#).is_empty(),
        "could-not-look allows, and without the module's own guard this FAULTS"
    );
}

/// (CLOUD-843) `check-verdict` decides for a consumer with no vocabulary of its
/// own and a check name this repository never posts: an objection is red and
/// named, a skip is not an answer, a truncated window is never the whole, and a
/// tree whose producer never ran is silent.
#[test]
fn the_check_verdict_preset_decides_for_a_consumer_that_is_not_this_one() {
    let bundle = loaded("check-verdict", tree_preset_row("verdict", "check-verdict"));
    let family = |conclusion: &str, window: &str| {
        let row = batten_facts::json::json!({
            "status": "completed",
            "conclusion": conclusion,
            "name": "lint",
            "started_at": "2026-08-12T03:00:00Z",
            "completed_at": "2026-08-12T03:01:00Z",
            "id": 1,
        });
        batten_facts::json::json!({"tree": {"records": {"check-runs": [
            format!("row\t{row}"),
            window,
        ]}}})
        .to_string()
    };
    let whole = "window\tstate=whole\tread=1\tkept=1";

    let red = decided(&bundle, &family("failure", whole));
    assert_eq!(red.len(), 1, "one objection, one finding");
    assert_eq!(bundle.attribute(&red[0]), "check grade red");

    let early = decided(&bundle, &family("skipped", whole));
    assert_eq!(early.len(), 1, "a skip judged nothing");
    assert_eq!(bundle.attribute(&early[0]), "check grade early");

    // THE ANTI-VACUITY MIRROR, then the two readings that are not verdicts.
    assert!(
        decided(&bundle, &family("success", whole)).is_empty(),
        "a pass is clean"
    );
    let partial = decided(
        &bundle,
        &family(
            "success",
            "window\tstate=truncated\tread=1\tkept=1\ttotal=9\tpages=1",
        ),
    );
    assert_eq!(partial.len(), 1, "a prefix is never the whole");
    assert_eq!(bundle.attribute(&partial[0]), "check read partial");
    assert!(
        decided(&bundle, r#"{"tree":{"records":{}}}"#).is_empty(),
        "no producer ran, so nothing is judged"
    );
    assert!(
        decided(&bundle, r#"{"tree":{"records":null}}"#).is_empty(),
        "could-not-look allows, and without the module's own guard this FAULTS"
    );
}

/// (CLOUD-1279) A `mediated_call` module reading `input.tree.*` is refused at
/// load, and its anti-vacuity mirror still loads.
///
/// The class is CLOUD-845's — a module reads a key its document does not carry,
/// Rego takes undefined as *does not hold*, and a dead gate is byte-identical to
/// a clean tree. The guard closed it on the tree surface and early-returned on
/// every other, so the same defect survived intact one scope over. The mirror is
/// what makes this a gate rather than a refusal of everything (CLOUD-418).
#[test]
fn a_mediated_module_reading_a_tree_key_is_refused_at_load() {
    let root = scratch("cross-surface");
    // RAISES NOTHING, deliberately. A fixture that emitted a verdict would be
    // refused by `check_verdicts_are_declared` first — under `Vocabulary::EMPTY`
    // no consumer token is declared — and the test would then pass on the wrong
    // refusal, which is the shape it exists to catch one level down.
    fs::write(
        root.join("crossed.rego"),
        "package batten\nimport rego.v1\nrules contains \"crossed\"\n\
         reaches if { input.tree.tracked[_] }\n",
    )
    .expect("write module");
    let crossed: Rule = batten_facts::json::from_value(batten_facts::json::json!({
        "id": "crossed",
        "kind": "policy",
        "scope": "mediated_call",
        "module": "crossed.rego",
        "severity": "deny",
    }))
    .expect("a mediated row");

    let err = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[crossed],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("a mediated module cannot read the tree document");
    let text = format!("{err}");
    assert!(
        text.contains("tracked"),
        "names the key it reached for: {text}"
    );
    assert!(
        text.contains("crossed.rego"),
        "and the module, pointer-only: {text}"
    );

    // THE ANTI-VACUITY MIRROR. `input.tree.tracked` is a key the engine emits
    // perfectly well — on the OTHER surface — so a guard comparing against a key
    // set would have waved it through. The same module, tree-scoped, loads.
    let fine: Rule = batten_facts::json::from_value(batten_facts::json::json!({
        "id": "crossed",
        "kind": "policy",
        "scope": "tree",
        "module": "crossed.rego",
        "severity": "deny",
    }))
    .expect("a tree row");
    policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[fine],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("the same module on the surface that emits the key");
}

/// (CLOUD-1279) The mirror direction: a `tree` module reading `input.facts.*` is
/// refused, and a mediated module reading it still loads.
///
/// This half fell through for a different reason than the mediated half — the
/// loop only inspected paths it could `strip_prefix("tree.")`, so a tree module
/// reaching for the call surface was never looked at at all. `input.facts` is
/// `Surface::Hook` and `tree_document` never emits it, so such a module is dead
/// in exactly the way CLOUD-845 records.
#[test]
fn a_tree_module_reading_a_call_fact_is_refused_at_load() {
    let root = scratch("cross-surface-mirror");
    fs::write(
        root.join("reversed.rego"),
        "package batten\nimport rego.v1\nrules contains \"reversed\"\n\
         reaches if { input.facts.receipts[_] }\n",
    )
    .expect("write module");
    let row = |scope: &str| -> Rule {
        batten_facts::json::from_value(batten_facts::json::json!({
            "id": "reversed",
            "kind": "policy",
            "scope": scope,
            "module": "reversed.rego",
            "severity": "deny",
        }))
        .expect("a row the loader accepts")
    };

    let err = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[row("tree")],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("a tree module cannot read the call's facts");
    let text = format!("{err}");
    assert!(
        text.contains("facts"),
        "names the surface it reached for: {text}"
    );
    assert!(
        text.contains("reversed.rego"),
        "and the module, pointer-only: {text}"
    );

    // THE ANTI-VACUITY MIRROR. The same module, on the surface that emits
    // `facts`, loads — so this refuses a wrong surface rather than a fact.
    policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[row("mediated_call")],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("the same module on the surface that emits the fact");
}

/// (CLOUD-1280) `patch ship twice` refuses a target that
/// already carries this work, and is silent on one that does not.
///
/// The deny and its anti-vacuity mirror, plus the two answers that are NOT
/// verdicts — a target nothing could scan, and could-not-look. Without the
/// mirror the deny is satisfied by a module that refuses everything (CLOUD-418).
#[test]
fn the_landing_loop_preset_refuses_a_reland_and_is_green_by_turns() {
    let bundle = loaded("landing-reland", tree_preset_row("landing", "landing-loop"));

    let answered = |answer: &str| format!(r#"{{"tree":{{"landing":{{"origin/main":{answer}}}}}}}"#);

    let landed = decided(
        &bundle,
        &answered(r#"{"verdict":"landed","landed":true,"unlanded":[]}"#),
    );
    assert_eq!(landed.len(), 1, "the target already carries this work");
    assert_eq!(
        bundle.attribute(&landed[0]),
        "patch ship twice",
        "a preset finding names its own predicate id"
    );

    // THE SQUASH SHAPE. `landed` is true through the cumulative diff while
    // `unlanded` is non-empty, so a module written over the array would call
    // this branch outstanding — the false negative patch identity exists to
    // prevent, and the case that discriminates this predicate from that one.
    assert_eq!(
        decided(
            &bundle,
            &answered(r#"{"verdict":"landed","landed":true,"unlanded":["1111111"]}"#)
        )
        .len(),
        1,
        "a squash-landed branch is landed even though unlanded is not empty"
    );

    // NOTHING TO LAND IS NOT A DUPLICATE, and this is the case that keeps the
    // predicate about an ATTEMPT rather than about a STATE. `landed` is true
    // here, so a module reading the boolean refuses every clean checkout sitting
    // on the trunk — which is what this one did until the four `cli::` fixtures
    // built from the committed config reported it.
    assert!(
        decided(
            &bundle,
            &answered(r#"{"verdict":"nothing_to_land","landed":true,"unlanded":[]}"#)
        )
        .is_empty(),
        "a branch with no distinct work has no duplicate to warn about"
    );

    // THE ANTI-VACUITY MIRROR.
    assert!(
        decided(
            &bundle,
            &answered(r#"{"verdict":"partially_landed","landed":false,"unlanded":["1111111"]}"#)
        )
        .is_empty(),
        "outstanding work may be landed, or this refuses everything"
    );

    // An UNPROVEN absence is not a negative: the scan is windowed and whether it
    // was truncated is not projected, so this must not read as landed.
    assert!(
        decided(
            &bundle,
            &answered(
                r#"{"verdict":"not_landed_within_window","landed":false,"unlanded":["1111111"]}"#
            )
        )
        .is_empty(),
        "an unproven absence is not a landing verdict"
    );

    // The two could-not-look channels, which the family keeps apart.
    assert!(
        decided(&bundle, r#"{"tree":{"landing":{}}}"#).is_empty(),
        "a declared target that could not be scanned is absent, not a negative"
    );
    assert!(
        decided(&bundle, r#"{"tree":{"landing":null}}"#).is_empty(),
        "could-not-look allows, and without the module's own guard this FAULTS"
    );
}

/// (CLOUD-1280) `lease grant other` refuses a live lease held by
/// another branch, and ALLOWS every reading it cannot take.
///
/// The fail-open asymmetry is the load-bearing half of this predicate, so the
/// suite has to show three outcomes rather than two: a refusal, a clean
/// authorisation, and a could-not-look that is distinguishable from both. A pair
/// alone cannot tell a gate that allows on doubt from one that refuses on it.
#[test]
fn the_landing_loop_preset_refuses_a_lease_held_elsewhere_and_fails_open() {
    let bundle = loaded("landing-lease", tree_preset_row("landing", "landing-loop"));

    // ONE RECORD NAME, AND IT IS DELIBERATELY NOT A PLAUSIBLE ONE. The record's
    // name is the CONSUMER's, so a preset must not read it by name — a fixture
    // naming something this repository actually declares would let a module that
    // does read it by name pass here (non-negotiable rule 1).
    let recorded = |line: &str| format!(r#"{{"tree":{{"records":{{"x":["{line}"]}}}}}}"#);

    let held = decided(&bundle, &recorded("lease held-elsewhere - mine"));
    assert_eq!(held.len(), 1, "a live lease grading this clone out");
    assert_eq!(
        bundle.attribute(&held[0]),
        "lease grant other",
        "a preset finding names its own predicate id"
    );

    // THE ANTI-VACUITY MIRROR.
    assert!(
        decided(&bundle, &recorded("lease authorised - mine")).is_empty(),
        "a lease that authorises this branch allows, or this refuses everything"
    );

    // THE THIRD OUTCOME, and the one the whole asymmetry turns on. An exit status
    // the consumer's table left unmapped records `-`, which equals neither
    // verdict token — so the refusal cannot hold and the fleet keeps moving. A
    // port that got this backwards would stop EVERY job on a lease it could not
    // read, where waving one matrix through costs one matrix.
    assert!(
        decided(&bundle, &recorded("lease - - mine")).is_empty(),
        "an unreadable lease ALLOWS, and is distinguishable from both verdicts"
    );

    // THE ADMITTED SUCCESSOR (CLOUD-369) — the row that needed `Value::Branch` to
    // exist at all, because it is the one comparison `land-lock status` cannot
    // make: it grades the lease against the CLONE, never against the branch. A
    // module without this clause denies where the bash it replaces allows, and
    // cancels the very run the reservation exists to start.
    assert!(
        decided(&bundle, &recorded("lease held-elsewhere mine mine")).is_empty(),
        "a branch that reserved the slot behind the holder may spend"
    );
    assert_eq!(
        decided(&bundle, &recorded("lease held-elsewhere theirs mine")).len(),
        1,
        "and a reservation for SOMEBODY ELSE does not admit this branch — without \
         this the clause above is satisfied by any reservation at all"
    );

    // A detached HEAD has no branch to compare, which is a state rather than an
    // error, so it allows.
    assert!(
        decided(&bundle, &recorded("lease held-elsewhere - -")).is_empty(),
        "a clone with no branch cannot be compared, so it allows"
    );

    // THE HISTORY. `recorder_records` appends and never truncates, so yesterday's
    // refusal sits above today's authorisation in one file — a module reading the
    // whole list refuses forever. This is what holds the last-line reading, and
    // it is also why the module builds an ARRAY rather than a `contains` set: a
    // set is unordered and de-duplicating, so "the last line" is not recoverable
    // from one. The module had that defect first.
    assert!(
        decided(
            &bundle,
            r#"{"tree":{"records":{"x":["lease held-elsewhere - mine","lease authorised - mine"]}}}"#
        )
        .is_empty(),
        "a stale refusal does not outlive the lease it graded"
    );

    // A line of another shape is not a lease: the store holds every recorder's
    // lines, so selecting on position alone would read an unrelated row's columns
    // through this lens.
    assert!(
        decided(&bundle, &recorded("filed CLOUD-1 ready mine")).is_empty(),
        "another recorder's line is not read as a lease"
    );

    // Could-not-look, and without the module's own guard this FAULTS rather than
    // merely missing — taking the whole bundle down at exit 0's expense.
    assert!(
        decided(&bundle, r#"{"tree":{"records":null}}"#).is_empty(),
        "no recorder declared is could-not-look, and it allows"
    );
}

/// (CLOUD-1335) `replay halt conflict` refuses a lap that conflicted and
/// is silent on one that replayed.
///
/// **This is the case both of the module's declared mutations must redden, and
/// they reach it from opposite sides.** `conflict-unread` makes the predicate
/// never fire, which only the deny half catches; `clean-lap-unpriced` makes it
/// fire on everything, which only the anti-vacuity half catches. A module that
/// refuses nothing and a module that refuses everything are both non-gates
/// (CLOUD-418), and no single mutation reaches both — so the halves are one case
/// rather than two, because a mutation is scored against a named case.
#[test]
fn the_landing_loop_preset_stops_a_conflicted_lap_and_is_green_by_turns() {
    let bundle = loaded("landing-replay", tree_preset_row("landing", "landing-loop"));

    // ONE RECORD NAME, AND DELIBERATELY NOT A PLAUSIBLE ONE — the record's name is
    // the CONSUMER's, so a fixture naming something this repository declares would
    // let a module that reads it by name pass here (non-negotiable rule 1).
    let recorded = |line: &str| format!(r#"{{"tree":{{"records":{{"x":["{line}"]}}}}}}"#);

    let stopped = decided(&bundle, &recorded("rebase conflicted abc1234 shared.txt"));
    assert_eq!(stopped.len(), 1, "a lap whose replay conflicted");
    assert_eq!(
        bundle.attribute(&stopped[0]),
        "replay halt conflict",
        "a preset finding names its own predicate id"
    );

    // THE ANTI-VACUITY MIRROR, and the half `clean-lap-unpriced` is aimed at.
    assert!(
        decided(&bundle, &recorded("rebase replayed abc1234 -")).is_empty(),
        "a clean replay laps on, or this refuses everything"
    );
    assert!(
        decided(&bundle, &recorded("rebase current abc1234 -")).is_empty(),
        "an already-current branch replayed nothing, so nothing conflicted"
    );

    // COULD-NOT-LOOK ALLOWS, and is distinguishable from both verdicts. A lap that
    // stopped every branch whose replay outcome it could not read would be worse
    // than one that ran: the loop's whole economy is that a refusal costs a lap
    // and a false refusal costs a person.
    assert!(
        decided(&bundle, &recorded("rebase - - -")).is_empty(),
        "an unresolved replay outcome allows"
    );

    // THE HISTORY, which is what holds the last-line reading. A conflict resolved
    // on the next lap is resolved; a module reading the whole list refuses the
    // branch forever, which is the defect its sibling had first.
    assert!(
        decided(
            &bundle,
            r#"{"tree":{"records":{"x":["rebase conflicted abc1234 shared.txt","rebase replayed def5678 -"]}}}"#
        )
        .is_empty(),
        "a conflict a later lap resolved does not outlive its resolution"
    );

    // Another recorder's line is not a replay outcome — the store holds every
    // recorder's lines, so selecting on position alone reads foreign columns.
    assert!(
        decided(&bundle, &recorded("lease conflicted abc1234 shared.txt")).is_empty(),
        "another recorder's line is not read as a replay outcome"
    );

    // Could-not-look over the whole store, and without the module's `is_object`
    // guard this FAULTS rather than missing — taking the bundle down.
    assert!(
        decided(&bundle, r#"{"tree":{"records":null}}"#).is_empty(),
        "no recorder declared is could-not-look, and it allows"
    );
}

/// (CLOUD-1338) `wait read both` refuses a lap that read both sides of
/// its race and is silent on one that read a single answer.
///
/// **The case both declared mutations must redden, from opposite sides.**
/// `loser-read` makes the predicate never fire, which only the deny half
/// catches; `single-answer-unpriced` makes it fire on every wait, which only the
/// anti-vacuity half catches.
///
/// The two readings after them are the ones a naive port gets wrong. A VOIDED
/// loser is the design working and must not be refused — a module counting
/// recorded lines rather than answering arms refuses it. And one arm that read
/// TWICE is still one answer: a module that de-duplicated nothing would refuse a
/// lap whose poller merely retried.
#[test]
fn the_landing_loop_preset_refuses_a_lap_that_read_both_answers() {
    let bundle = loaded("landing-wait", tree_preset_row("landing", "landing-loop"));

    // ONE RECORD NAME, DELIBERATELY NOT A PLAUSIBLE ONE — the record's name is
    // the CONSUMER's, so a preset must not read it by name.
    let recorded = |lines: &str| format!(r#"{{"tree":{{"records":{{"x":[{lines}]}}}}}}"#);

    let both = decided(
        &bundle,
        &recorded(r#""wait green success abc1234","wait stale moved abc1234""#),
    );
    assert_eq!(both.len(), 1, "a lap that read both sides of the race");
    assert_eq!(
        both[0].subjects.len(),
        2,
        "the refusal counts the arms AND names the commit they agreed on"
    );
    assert_eq!(
        bundle.attribute(&both[0]),
        "wait read both",
        "a preset finding names its own predicate id"
    );

    // THE ANTI-VACUITY MIRROR.
    assert!(
        decided(&bundle, &recorded(r#""wait green success abc1234""#)).is_empty(),
        "one answer laps on, or this refuses every wait"
    );

    // THE LOSER IS VOIDED, AND THE RECORD SHOWS IT. The lap raced, one arm
    // answered, the other was abandoned unread — the design working.
    assert!(
        decided(
            &bundle,
            &recorded(r#""wait green success abc1234","wait stale - abc1234""#)
        )
        .is_empty(),
        "a voided loser is the race working, not a second answer"
    );

    // LOOKING TWICE IS NOT ANSWERING TWICE.
    assert!(
        decided(
            &bundle,
            &recorded(r#""wait green success abc1234","wait green success abc1234""#)
        )
        .is_empty(),
        "one arm that re-read is still one arm"
    );

    // Neither arm could look — a statement about the forge, not about the lap.
    assert!(
        decided(
            &bundle,
            &recorded(r#""wait green - abc1234","wait stale - abc1234""#)
        )
        .is_empty(),
        "could-not-look on both arms allows"
    );

    assert!(
        decided(&bundle, r#"{"tree":{"records":null}}"#).is_empty(),
        "no recorder declared is could-not-look, and it allows"
    );
}

// --- ejecting a vendored module (CLOUD-2290) ---------------------------------

/// The `claude-code-cloud` row, mediated, excepting `except`.
fn cloud_row(except: &[&str]) -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": "cloud",
        "kind": "policy",
        "scope": "mediated_call",
        "preset": "claude-code-cloud",
        "except": except,
        "severity": "deny",
    }))
    .expect("a preset row with an except list")
}

/// A plan-mode Edit of a tracked file: the call `plan write refused` exists for.
const PLAN_MODE_EDIT: &str = r#"{"call":{"event":"pre-tool","permission-mode":"plan","tool":"Edit","arguments":{"file_path":"/repo/src/lib.rs"},"segments":null,"programs":[]}}"#;

/// A module excepted from its preset no longer claims its ids, so a local copy
/// declaring the same ids loads beside the rest of the preset. Without the
/// `except` the same two rows collide, which is what makes the case discriminate.
#[test]
fn an_excepted_module_lets_a_local_copy_load_without_collision() {
    let manifest = batten::preset_catalog::find("claude-code-cloud").expect("the preset ships");
    let dispatch = manifest
        .module("subagent-is-preapproved")
        .expect("the module ships");
    assert_eq!(
        manifest.closure(dispatch).len(),
        1,
        "the premise: this module calls no sibling's helper, so it can move alone"
    );
    let root = scratch("except-copy");
    // The header an eject writes, which is what lets the copy keep the preset's
    // own inline patterns.
    let copied = format!(
        "# batten-ejected: claude-code-cloud/subagent-is-preapproved version {}\n{}",
        manifest.version,
        dispatch.text()
    );
    fs::write(root.join("dispatch.rego"), &copied).expect("write the copy");
    let copy: Rule = batten_facts::json::from_value(batten_facts::json::json!({
        "id": "mine",
        "kind": "policy",
        "scope": "mediated_call",
        "module": "dispatch.rego",
        "severity": "deny",
    }))
    .expect("an in-repo row");

    let collision = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[cloud_row(&[]), copy.clone()],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("without except, the copy and the vendored module claim one id");
    assert!(
        format!("{collision}").contains("dispatch.rego"),
        "{collision}"
    );

    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[cloud_row(&["subagent-is-preapproved"]), copy.clone()],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("the excepted module steps aside for the copy");
    assert_eq!(bundles.len(), 2);

    // The copy keeps the PRESET'S patterns, not a licence for new ones.
    fs::write(
        root.join("dispatch.rego"),
        format!("{copied}\nextra(tool) if regex.match(`^mine$`, tool)\n"),
    )
    .expect("extend the copy");
    let added = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[cloud_row(&["subagent-is-preapproved"]), copy],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("a regex the consumer wrote is declared as a [[pattern]] row");
    assert!(format!("{added}").contains("^mine$"), "{added}");
}

#[test]
fn an_except_naming_no_module_is_refused_at_load() {
    let root = scratch("except-unknown");
    let err = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[cloud_row(&["plan-mode-refuses-write"])],
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect_err("an except that excepts nothing");
    let text = format!("{err}");
    assert!(
        text.contains("plan-mode-refuses-write`"),
        "names it: {text}"
    );
    assert!(
        text.contains("plan-mode-refuses-writes"),
        "and what the preset does ship there: {text}"
    );
    // A module the preset ships at the OTHER scope excepts nothing here either.
    assert!(
        policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::disk::Disk
            ),
            &root,
            &[cloud_row(&["mcp-grants-are-honoured"])],
            policy::Vocabulary::EMPTY,
            policy::ModuleChecks::Run,
            None,
        )
        .is_err(),
        "a tree module named on a mediated row"
    );
}

const CLOUD_CONFIG: &str = r#"version = 1

[[rule]]
id = "cloud"
kind = "policy"
scope = "mediated_call"
preset = "claude-code-cloud"
severity = "deny"
"#;

/// The closure of `plan-mode-refuses-writes` in the shipped preset: the two
/// modules it calls; `allowed-call-is-preapproved`, which calls
/// `some_output_redirect` out of `read-only-is-preapproved` and so cannot stay
/// vendored once that module leaves; and `write-is-preapproved`, which declares
/// `call grant now` beside it, an id two bundles cannot both claim.
const PLAN_CLOSURE: &[&str] = &[
    "policy/claude-code-cloud/allowed-call-is-preapproved.rego",
    "policy/claude-code-cloud/plan-mode-refuses-writes.rego",
    "policy/claude-code-cloud/read-only-is-preapproved.rego",
    "policy/claude-code-cloud/unwatch-is-preapproved.rego",
    "policy/claude-code-cloud/write-is-preapproved.rego",
];

/// Eject into a fresh repository holding only [`CLOUD_CONFIG`].
fn ejected(name: &str) -> PathBuf {
    let dir = common::scratch_repo(name);
    common::write(&dir, "batten.toml", CLOUD_CONFIG);
    let outcome = common::run(
        &dir,
        &[
            "preset",
            "eject",
            "claude-code-cloud/plan-mode-refuses-writes",
        ],
    );
    assert!(
        outcome.status.success(),
        "{}{}",
        common::stdout(&outcome),
        common::stderr(&outcome)
    );
    dir
}

/// `plan-mode-refuses-writes` calls `read_only` and `unwatch_method`, which two
/// siblings define, so ejecting it alone would not compile. The eject carries
/// both, excepts all three, and the copies decide a plan-mode write exactly as
/// the vendored modules did.
#[test]
fn ejecting_plan_mode_refuses_writes_carries_its_call_closure() {
    let dir = ejected("eject-closure");
    for path in PLAN_CLOSURE {
        let text = batten::fsio::stream::source_text(dir.join(path)).expect("the copy is written");
        assert!(
            text.starts_with("# batten-ejected: claude-code-cloud/"),
            "{path} records where it came from"
        );
        assert!(
            !text.contains("#MUTANT"),
            "{path} drops the rows naming this crate's suite"
        );
    }
    let written = fs::read_dir(dir.join("policy/claude-code-cloud"))
        .expect("the folder")
        .count();
    assert_eq!(written, PLAN_CLOSURE.len(), "the closure and nothing more");

    let (config, _) = batten::loader::config::load_authority(
        &batten::run_cache::ParseCache::off(),
        &dir.join("batten.toml"),
    )
    .expect("the edited config");
    let cloud = config
        .rules()
        .iter()
        .find(|rule| rule.id == "cloud")
        .expect("kept");
    assert_eq!(
        cloud.except,
        [
            "allowed-call-is-preapproved",
            "plan-mode-refuses-writes",
            "read-only-is-preapproved",
            "unwatch-is-preapproved",
            "write-is-preapproved"
        ]
    );
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &dir,
        config.rules(),
        policy::Vocabulary::EMPTY,
        policy::ModuleChecks::Run,
        None,
    )
    .expect("the vendored remainder and the copies both load");
    let copies = bundles
        .iter()
        .find(|bundle| bundle.id() == "claude-code-cloud ejected")
        .expect("the copies' row");
    let refused = decided(copies, PLAN_MODE_EDIT);
    assert!(
        refused
            .iter()
            .any(|violation| violation.verdict == "plan write refused"),
        "the copy refuses the write: {refused:?}"
    );
    let vendored = bundles
        .iter()
        .find(|bundle| bundle.id() == "cloud")
        .expect("kept");
    assert!(
        decided(vendored, PLAN_MODE_EDIT).is_empty(),
        "and the vendored remainder no longer does"
    );

    // A second eject of the same module finds its copy and changes nothing.
    let again = common::run(
        &dir,
        &[
            "preset",
            "eject",
            "claude-code-cloud/plan-mode-refuses-writes",
        ],
    );
    assert!(!again.status.success(), "a copy already exists");
}

/// The `red-head` preset as the one rule of a config.
const RED_HEAD_CONFIG: &str = r#"version = 1

[[rule]]
id = "red"
kind = "policy"
scope = "mediated_call"
preset = "red-head"
severity = "deny"
"#;

/// `module` (`<preset>/<module>`), ejected into a fresh repository under
/// `config`.
fn ejected_module(name: &str, config: &str, module: &str) -> PathBuf {
    let dir = common::scratch_repo(name);
    common::write(&dir, "batten.toml", config);
    let outcome = common::run(&dir, &["preset", "eject", module]);
    assert!(
        outcome.status.success(),
        "{}{}",
        common::stdout(&outcome),
        common::stderr(&outcome)
    );
    dir
}

/// Rewrite the copy at `path`'s recorded preset version from `shipped` to `to`.
fn rewind(dir: &std::path::Path, path: &str, shipped: &semver::Version, to: &semver::Version) {
    let text = batten::fsio::stream::source_text(dir.join(path)).expect("the copy");
    let behind = text.replacen(
        &format!("version {shipped}\n"),
        &format!("version {to}\n"),
        1,
    );
    assert_ne!(behind, text, "the premise: the header carried the version");
    fs::write(dir.join(path), behind).expect("rewind the copy");
}

/// `batten check` in `dir`: whether it passed, and everything it said.
fn checked(dir: &std::path::Path) -> (bool, String) {
    let out = common::run(dir, &["check"]);
    (
        out.status.success(),
        format!("{}{}", common::stdout(&out), common::stderr(&out)),
    )
}

/// A copy recorded at an older version IN THE SAME MAJOR as this binary ships
/// is reported, naming the file, and only advised: the shipped preset admits
/// more or rewords, so the copy is stricter or equal (CLOUD-2822). At the
/// shipped version it is silent.
///
/// THE PREMISE IS `red-head`, not `claude-code-cloud`: a preset at `X.0.0` has
/// no older version in its own major, and `claude-code-cloud` went to `1.0.0`,
/// so this case needs a preset whose shipped version has a minor or a patch to
/// step back over. The major arm is `an_ejected_module_a_major_behind_is_refused`.
#[test]
fn an_ejected_module_behind_the_manifest_version_is_reported() {
    let path = "policy/red-head/no-push-over-unread-red.rego";
    let dir = ejected_module(
        "eject-drift",
        RED_HEAD_CONFIG,
        "red-head/no-push-over-unread-red",
    );
    // The eject removed the `red` row its only module left compiling nothing,
    // so the copy loads and decides: a refused config would read as silence.
    let (fresh, said) = checked(&dir);
    assert!(fresh, "the ejected config loads: {said}");
    assert!(!said.contains("module pin stale"), "a fresh copy: {said}");

    let shipped = batten::preset_catalog::find("red-head")
        .expect("the preset ships")
        .version
        .clone();
    let older = if shipped.patch > 0 {
        semver::Version::new(shipped.major, shipped.minor, 0)
    } else {
        semver::Version::new(shipped.major, 0, 0)
    };
    assert!(
        older < shipped && older.major == shipped.major,
        "the premise: {shipped} has an older version in its own major"
    );
    rewind(&dir, path, &shipped, &older);

    let (passed, said) = checked(&dir);
    assert!(
        said.contains("module pin stale") && said.contains(path),
        "names the class and the copy: {said}"
    );
    assert!(passed, "a warning, never a refusal: {said}");
}

/// A copy a MAJOR behind is refused, naming the file: the shipped preset now
/// refuses something the copy admits, so the copy is a gate the binary no
/// longer agrees with (CLOUD-2822).
#[test]
fn an_ejected_module_a_major_behind_is_refused() {
    let dir = ejected("eject-drift-major");
    let path = "policy/claude-code-cloud/unwatch-is-preapproved.rego";
    let shipped = batten::preset_catalog::find("claude-code-cloud")
        .expect("the preset ships")
        .version
        .clone();
    assert!(
        shipped.major >= 1,
        "the premise: {shipped} has a major to fall behind"
    );
    rewind(
        &dir,
        path,
        &shipped,
        &semver::Version::new(shipped.major - 1, 0, 0),
    );

    let (passed, said) = checked(&dir);
    assert!(
        said.contains("batten deny module pin stale") && said.contains(path),
        "refuses, naming the class and the copy: {said}"
    );
    assert!(!passed, "a refusal: {said}");
}

/// CLOUD-2354: no vendored preset carries its own copy of git's option table.
/// The engine projects `subcommand` and `global-options` once; a rule HEAD for
/// one of the three deleted parsers is a fifth copy drifting from the rest. A
/// comment naming one is not a parser, so the scan reads heads, not substrings.
#[test]
fn no_preset_parses_gits_global_options() {
    let head =
        regex::Regex::new(r"(?m)^(subcommand|value_of_global|some_word_before_is_not_global)\(")
            .unwrap();
    let mut pending = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/policy/presets")];
    let mut modules = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rego") {
                modules += 1;
                let text = batten::fsio::stream::source_text(&path).unwrap();
                assert!(
                    !head.is_match(&text),
                    "{} parses git's global options itself",
                    path.display()
                );
            }
        }
    }
    assert!(modules > 0, "the walk found no preset module");
}
