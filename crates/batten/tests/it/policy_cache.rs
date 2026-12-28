//! The hot path's bytecode cache (CLOUD-2236): a warm load compiles nothing, a
//! changed module is never answered from stale bytecode, and bytecode answers
//! exactly as the interpreter does — over a fixture and over this repository's
//! own mediated bundles.
//!
//! Counters, never clocks, for `policy_engine_count`'s reason: a warm load is
//! the absence of `Engine::new()`, and nextest's process-per-case keeps the
//! process-global count this case's alone.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use batten::config_model::Rule;
use batten::facts::Look;
use batten::policy;

/// A mediated row registering `module`.
fn row(id: &str, module: &str) -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": id,
        "kind": "policy",
        "scope": "mediated_call",
        "module": module,
        "severity": "deny",
    }))
    .expect("a policy row the loader accepts")
}

/// Every rule a caller reads: both refusal shapes, a pre-approval and a rewrite.
const ANSWERS_EVERY_RULE: &str = r#"
package batten.cached

import rego.v1

rules contains "write refused probe"

rules contains "read approved probe"

deny contains "bare refused probe" if input.call.operation == "delete"

violation contains {"rule": "write refused probe", "verdict": "write refused probe", "subjects": [{"path": input.call.path}]} if {
    input.call.operation == "write"
}

preapprove contains "read approved probe" if input.call.operation == "read"

rewrite contains {"rule": "read approved probe", "key": "timeout", "value": 600000} if {
    input.call.operation == "read"
}

test_never_compiled_on_the_hot_path if true
"#;

/// The same row, now refusing reads too: what an edit between two calls makes.
const EDITED: &str = r#"
package batten.cached

import rego.v1

rules contains "write refused probe"

violation contains {"rule": "write refused probe", "verdict": "write refused probe"} if {
    input.call.operation in {"write", "read"}
}
"#;

/// A scratch root holding `source` as its one module, with state contained.
fn root_with(name: &str, source: &str) -> std::path::PathBuf {
    common::scratch_state_root();
    // A REPOSITORY OF ITS OWN (CLOUD-2904): a bare scratch directory let the
    // load discover upward into this checkout.
    let root = common::scratch(&format!("policy-cache-{name}"));
    common::init_repo(&root);
    std::fs::write(root.join("cached.rego"), source).expect("write module");
    root
}

/// One load of the fixture row at `checks`.
fn load(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &std::path::Path,
    checks: policy::ModuleChecks,
) -> policy::Bundle {
    // The module's own tokens, declared, so the checked load accepts them.
    let verdicts: &'static [batten::config_model::DeclaredVerdict] =
        Box::leak(common::verdicts_in(root).into_boxed_slice());
    let vocabulary = policy::Vocabulary {
        verdicts,
        ..policy::Vocabulary::EMPTY
    };
    // A ROW ID OF THE CASE'S OWN (CLOUD-2904): the shared cache holds one
    // entry per row id, so cases loading one id at once overwrote each
    // other's entry between a compile and its re-read.
    let id = format!(
        "policy-cached-{}",
        root.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    );
    policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            stores,
            &batten::fsio::disk::Disk,
        ),
        root,
        &[row(&id, "cached.rego")],
        vocabulary,
        checks,
        None,
    )
    .expect("the fixture loads")
    .remove(0)
}

/// What a hook call reads off a bundle: its refusals, grants and rewrites.
type Decided = (
    Look<Vec<policy::Violation>>,
    Look<Vec<String>>,
    Look<Vec<policy::Rewrite>>,
);

/// Everything a hook call reads off a bundle for `input`, in one comparable value.
fn decided(bundle: &policy::Bundle, input: &str) -> Decided {
    decided_in(None, bundle, input)
}

/// [`decided`], asked through one call's answer memo.
fn decided_in(answers: Option<&policy::Answers>, bundle: &policy::Bundle, input: &str) -> Decided {
    (
        policy::deny_in(answers, bundle, input),
        policy::preapprove_in(answers, bundle, input),
        policy::rewrite_in(answers, bundle, input),
    )
}

const CALLS: [&str; 5] = [
    "{}",
    r#"{"call":{"operation":"write","path":"src/lib.rs"}}"#,
    r#"{"call":{"operation":"read"}}"#,
    r#"{"call":{"operation":"delete"}}"#,
    r#"{"call":{"operation":"exec","command":"git status"}}"#,
];

/// One load of `root`'s module under the fixed row id `id`, at `checks`.
fn load_as(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &std::path::Path,
    id: &str,
    checks: policy::ModuleChecks,
) -> policy::Bundle {
    let verdicts: &'static [batten::config_model::DeclaredVerdict] =
        Box::leak(common::verdicts_in(root).into_boxed_slice());
    let vocabulary = policy::Vocabulary {
        verdicts,
        ..policy::Vocabulary::EMPTY
    };
    policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            stores,
            &batten::fsio::disk::Disk,
        ),
        root,
        &[row(id, "cached.rego")],
        vocabulary,
        checks,
        None,
    )
    .expect("the fixture loads")
    .remove(0)
}

/// THE ENTRY IS THE CONTENT'S, NOT THE ROW ID'S (CLOUD-2904). Two modules
/// loaded under one row id both stay cached: each second load, hot-path and
/// checked, compiles no engine. Filed by row id, the second module's entry
/// replaced the first's, so every case that reused a fixture id re-compiled
/// the other's module on every load.
///
/// Fails by: an entry's path derived from the row id alone.
#[test]
fn two_modules_under_one_row_id_both_stay_cached() {
    let stores = batten_facts::unit_store::InMemory::default();
    let id = format!("policy-shared-id-{}", std::process::id());
    let first = root_with("shared-id-first", ANSWERS_EVERY_RULE);
    let second = root_with("shared-id-second", EDITED);
    for checks in [
        policy::ModuleChecks::SkipOnHotPath,
        policy::ModuleChecks::RunOverSelection,
    ] {
        let _ = load_as(&stores, &first, &id, checks);
        let _ = load_as(&stores, &second, &id, checks);
        let warm_first = load_as(&stores, &first, &id, checks);
        let warm_second = load_as(&stores, &second, &id, checks);
        assert_eq!(
            warm_first.engines() + warm_second.engines(),
            0,
            "at {checks:?}, both modules under one id must answer from the cache"
        );
    }
}

/// A COMPILED BUNDLE IS CACHED IN THE RUN'S OWN STORES (AU31). A run warms
/// only the unit stores it carries: a second run handed another set compiles
/// again. Nothing here touches the disk's stores, which every case of the run
/// shares.
///
/// Fails by: the bundle cache opened on the disk whatever stores the run carries.
#[test]
fn a_bundle_cached_in_one_runs_stores_is_never_another_runs() {
    let root = root_with("own-stores", ANSWERS_EVERY_RULE);
    let id = "policy-own-stores";
    let checks = policy::ModuleChecks::SkipOnHotPath;
    let ours = batten_facts::unit_store::InMemory::default();
    let cold = load_as(&ours, &root, id, checks);
    assert!(cold.engines() > 0, "THE PREMISE: the cold load compiles");
    assert_eq!(
        load_as(&ours, &root, id, checks).engines(),
        0,
        "the run's second load reads the bundle its first cached"
    );
    let theirs = batten_facts::unit_store::InMemory::default();
    assert!(
        load_as(&theirs, &root, id, checks).engines() > 0,
        "another run's stores hold none of ours"
    );
}

#[test]
fn a_warm_load_compiles_no_engine() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("warm", ANSWERS_EVERY_RULE);
    let cold = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    assert!(cold.engines() > 0, "THE PREMISE: the cold load compiles");
    let warm = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    assert_eq!(
        warm.engines(),
        0,
        "the second hot-path load of unchanged sources must read the cached \
         bytecode, not parse and compile the module again"
    );
    assert_eq!(warm.declared(), cold.declared());
    for input in CALLS {
        assert_eq!(decided(&warm, input), decided(&cold, input), "{input}");
    }
}

/// The hook loads with a RELATIVE root (`.`), and a cache keyed by the
/// repository's directory name must resolve that too, or every live call is a
/// miss. Spelled here from where this process stands, which never moves.
#[test]
fn a_warm_load_from_the_working_directory_compiles_no_engine() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("cwd", ANSWERS_EVERY_RULE);
    let standing = std::env::current_dir().expect("this process's directory");
    let up: std::path::PathBuf = standing
        .components()
        .filter(|part| matches!(part, std::path::Component::Normal(_)))
        .map(|_| "..")
        .collect();
    let here = up.join(root.strip_prefix("/").expect("an absolute scratch root"));
    assert!(here.is_relative() && here.is_dir(), "{}", here.display());
    let _cold = load(&stores, &here, policy::ModuleChecks::SkipOnHotPath);
    let warm = load(&stores, &here, policy::ModuleChecks::SkipOnHotPath);
    assert_eq!(
        warm.engines(),
        0,
        "a load at a relative root must find the entry its previous load wrote"
    );
    assert!(warm.is_bytecode());
}

/// CLOUD-2315: through one hook call's answer memo each rule of a bundle is
/// evaluated ONCE per input, however often it is asked — and the answers are
/// the ones an unmemoised evaluation gives. The memo is the call's own (AU30):
/// another call's holds none of its answers. A rule is evaluated with its
/// family and no other, so a call asking only `deny` never runs the grant's
/// rules.
#[test]
fn one_call_evaluates_each_rule_once() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("once", ANSWERS_EVERY_RULE);
    let _cold = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    let bundle = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    assert!(bundle.is_bytecode());
    let unscoped: Vec<Decided> = CALLS.iter().map(|input| decided(&bundle, input)).collect();
    let answers = policy::Answers::default();
    let call = Some(&answers);
    for (input, expected) in CALLS.iter().zip(&unscoped) {
        let before = policy::bytecode_evaluations(&bundle);
        assert_eq!(&decided_in(call, &bundle, input), expected, "{input}");
        // TWO, one per family asked: the adjudication, then the grant, whose
        // two rules share theirs. A `PostToolUse` asks only the first.
        assert_eq!(
            policy::bytecode_evaluations(&bundle) - before,
            2,
            "deny is one evaluation, and preapprove and rewrite share a second: {input}"
        );
        let before = policy::bytecode_evaluations(&bundle);
        assert_eq!(
            &decided_in(call, &bundle, input),
            expected,
            "{input}, asked again"
        );
        assert_eq!(
            policy::bytecode_evaluations(&bundle) - before,
            0,
            "deny, preapprove and rewrite asked again evaluate nothing: {input}"
        );
    }
    let before = policy::bytecode_evaluations(&bundle);
    for (input, expected) in CALLS.iter().zip(&unscoped) {
        assert_eq!(
            &decided_in(call, &bundle, input),
            expected,
            "{input}, after the others"
        );
    }
    assert_eq!(
        policy::bytecode_evaluations(&bundle) - before,
        0,
        "an input asked again after another is still answered from the memo"
    );
    let before = policy::bytecode_evaluations(&bundle);
    let _ = decided_in(Some(&policy::Answers::default()), &bundle, CALLS[1]);
    assert_eq!(
        policy::bytecode_evaluations(&bundle) - before,
        2,
        "another call's memo holds none of this call's answers: one per family"
    );
    let before = policy::bytecode_evaluations(&bundle);
    let _ = decided(&bundle, CALLS[1]);
    assert_eq!(
        policy::bytecode_evaluations(&bundle) - before,
        3,
        "with no memo, every ask evaluates"
    );
}

#[test]
fn an_edited_module_is_not_answered_from_stale_bytecode() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("edited", ANSWERS_EVERY_RULE);
    let first = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    let read = r#"{"call":{"operation":"read"}}"#;
    let Look::Is(before) = policy::deny(&first, read) else {
        panic!("the fixture answers");
    };
    assert!(before.is_empty(), "the first module refuses no read");

    std::fs::write(root.join("cached.rego"), EDITED).expect("edit module");
    let second = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    let Look::Is(after) = policy::deny(&second, read) else {
        panic!("the edited fixture answers");
    };
    assert_eq!(
        after.len(),
        1,
        "the edited module refuses a read; answering from the first module's \
         bytecode would let it through"
    );
}

/// A mediated module whose decision rides a `:=` bound to a string literal
/// (#1276). The `:=` guard (CLOUD-2696) was spliced one byte early, inside the
/// literal, so the hook path's bytecode bound `"read; op == op"` and let the
/// read through while the interpreter — and `policy test` — refused it.
const LITERAL_DECIDES: &str = r#"
package batten.cached

import rego.v1

rules contains "write refused probe"

refused_operation := op if {
	op := "read"
}

violation contains {"rule": "write refused probe", "verdict": "write refused probe"} if {
	input.call.operation == refused_operation
}
"#;

#[test]
fn a_hook_call_decides_a_literal_binding_as_the_interpreter_does() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("literal", LITERAL_DECIDES);
    // A checked load decides on bytecode too; its interpreter is the reference.
    let interpreted = load(&stores, &root, policy::ModuleChecks::RunOverSelection)
        .as_interpreted()
        .expect("a checked load keeps its interpreter");
    let compiled = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    assert!(compiled.is_bytecode(), "the hook path decides on bytecode");
    let read = r#"{"call":{"operation":"read"}}"#;
    let Look::Is(expected) = policy::deny(&interpreted, read) else {
        panic!("the interpreter answers");
    };
    assert_eq!(expected.len(), 1, "the interpreter refuses the read");
    assert_eq!(
        policy::deny(&compiled, read),
        Look::Is(expected),
        "the hook call refuses it too"
    );
}

/// #1276: every load decides on bytecode, and an unchanged module's second
/// load — at any [`policy::ModuleChecks`] — reads the `.rvm` entry instead of
/// compiling it; a changed module compiles afresh.
///
/// Fails by: a checked load (`check`, `enforce`) deciding on the interpreter,
/// as every one did before; a warm load compiling the program again; an edited
/// module answered from the entry its previous text wrote.
#[test]
fn an_unchanged_module_loads_its_program_from_the_cache_and_a_changed_one_recompiles() {
    let stores = batten_facts::unit_store::InMemory::default();
    let compiled = policy::Execution::Bytecode { cached: false };
    let cached = policy::Execution::Bytecode { cached: true };
    // A TEXT NO OTHER CASE COMPILES (CLOUD-2904): every case process shares
    // one policy cache, keyed by the module's text, so a first load is a
    // compile only for a text this run has not seen.
    let unique = format!(
        "{ANSWERS_EVERY_RULE}\n# {} {:?}\n",
        std::process::id(),
        batten_ambient::clock::real::wall()
    );
    let root = root_with("rvm-reuse", &unique);
    let first = load(&stores, &root, policy::ModuleChecks::Run);
    assert_eq!(
        first.execution(),
        compiled,
        "the first load compiles bytecode"
    );
    for checks in [
        policy::ModuleChecks::Run,
        policy::ModuleChecks::RunOverSelection,
        policy::ModuleChecks::SkipOnHotPath,
    ] {
        let again = load(&stores, &root, checks);
        assert_eq!(again.execution(), cached, "{checks:?} reads the entry");
        for input in CALLS {
            assert_eq!(decided(&again, input), decided(&first, input), "{input}");
        }
    }
    // A distinct text per load, so each one is an edit its predecessor's entry
    // does not answer.
    for checks in [
        policy::ModuleChecks::Run,
        policy::ModuleChecks::SkipOnHotPath,
    ] {
        std::fs::write(
            root.join("cached.rego"),
            format!(
                "{EDITED}\n# {checks:?}\n{}",
                &unique[ANSWERS_EVERY_RULE.len()..]
            ),
        )
        .expect("edit module");
        let edited = load(&stores, &root, checks);
        assert_eq!(
            edited.execution(),
            compiled,
            "{checks:?} recompiles an edit"
        );
        let Look::Is(refused) = policy::deny(&edited, r#"{"call":{"operation":"read"}}"#) else {
            panic!("the edited module answers");
        };
        assert_eq!(refused.len(), 1, "{checks:?} answers from the edited text");
    }
}

#[test]
fn bytecode_answers_as_the_interpreter_does() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("agree", ANSWERS_EVERY_RULE);
    let checked = load(&stores, &root, policy::ModuleChecks::Run);
    let interpreted = checked
        .as_interpreted()
        .expect("a checked load keeps its interpreter");
    let compiled = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    assert!(compiled.is_bytecode() && checked.is_bytecode() && !interpreted.is_bytecode());
    let mut refused = 0;
    for input in CALLS {
        let (denied, approved, rewritten) = decided(&compiled, input);
        assert_eq!(
            (denied.clone(), approved, rewritten),
            decided(&interpreted, input),
            "{input}"
        );
        if let Look::Is(found) = denied {
            refused += found.len();
        }
    }
    assert_eq!(refused, 2, "the corpus reaches both refusal shapes");
}

/// A module's own `with input as` cases reach the comparison, and both
/// evaluators answer each alike: the per-row body below, over one minimal
/// module (CLOUD-2904). The committed rows are `mediated_rows_over_the_tree`'s.
#[test]
fn a_modules_own_cases_reach_the_comparison() {
    let stores = batten_facts::unit_store::InMemory::default();
    let root = root_with("cases", WITH_CASES);
    let checked = load(&stores, &root, policy::ModuleChecks::RunOverSelection);
    let interpreted = checked
        .as_interpreted()
        .expect("a checked load keeps its interpreter");
    let compiled = load(&stores, &root, policy::ModuleChecks::SkipOnHotPath);
    let cases = policy::case_inputs(&interpreted).expect("its case inputs are readable");
    assert!(!cases.is_empty(), "its `with input as` cases are collected");
    for input in &cases {
        assert_eq!(
            decided(&compiled, input),
            decided(&interpreted, input),
            "{input}"
        );
    }
}

/// One refusal and one case proving it, `with input as`.
const WITH_CASES: &str = r#"
package batten.cached

import rego.v1

rules contains "write refused probe"

violation contains {"rule": "write refused probe", "verdict": "write refused probe"} if {
    input.call.operation == "write"
}

test_a_write_is_refused if {
    count(violation) == 1 with input as {"call": {"operation": "write"}}
}
"#;

/// The same agreement over every bundle this repository enables on the
/// mediated surface, so a construct the bytecode compiler reads differently is
/// found here rather than as a wrong verdict on a tool call.
///
/// ONE CASE PER MEDIATED ROW (CLOUD-2904): the loop over all of them ran past
/// nextest's kill in one process. The corpus floor the loop summed is held
/// per row: a mediated row whose module writes `with input as` yields case
/// inputs. Each reads the committed config, so each is `#[ignore]`d out of the
/// suite and run by `tree-gates`; the comparison itself is held over minimal
/// modules by `bytecode_answers_as_the_interpreter_does` and
/// `a_modules_own_cases_reach_the_comparison`.
mod mediated_rows_over_the_tree {
    crate::policy_rows::per_row_ignored!(super::mediated_row_answers_alike);
}

/// The repository's mediated rows, in declaration order.
fn mediated(resolved: &batten::loader::resolve::Resolved) -> Vec<Rule> {
    resolved
        .rules
        .iter()
        .filter(|rule| {
            rule.kind == batten::config_model::RuleKind::Policy
                && rule.scope == batten::preset_catalog::RuleScope::MediatedCall
        })
        .cloned()
        .collect()
}

/// This repository enables mediated policy, each row with a slot. Reads the
/// committed config, so it is `tree-gates`' (CLOUD-2904).
#[test]
#[ignore = "the committed config's half, run by the `tree-gates` step"]
fn mediated_slots_over_the_tree() {
    let (_, resolved) = crate::policy_rows::resolved();
    let count = mediated(&resolved).len();
    assert!(count > 0, "this repository enables mediated policy");
    crate::policy_rows::hold_slots(count, "mediated rows");
}

/// The mediated row at `slot` answers alike compiled and interpreted.
fn mediated_row_answers_alike(slot: usize) {
    let (repo, resolved) = crate::policy_rows::resolved();
    let Some(row) = mediated(&resolved).into_iter().nth(slot) else {
        return;
    };
    let rows = [row];
    let vocabulary = policy::Vocabulary {
        patterns: &resolved.patterns,
        verdicts: &resolved.verdicts,
        words: None,
        recorders: &resolved.recorders,
        registers: &resolved.registers,
        traversals: &resolved.traversals,
        records: &resolved.records,
    };
    let stores = batten_facts::unit_store::InMemory::default();
    let load_at = |checks| {
        policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &stores,
                &batten::fsio::disk::Disk,
            ),
            &repo,
            &rows,
            vocabulary,
            checks,
            None,
        )
        .expect("loads")
    };
    // A checked load decides on bytecode too now (#1276); its interpreter,
    // kept for the checks, is what the bytecode is compared against.
    let interpreted: Vec<policy::Bundle> = load_at(policy::ModuleChecks::RunOverSelection)
        .iter()
        .map(|bundle| {
            bundle
                .as_interpreted()
                .expect("a checked load keeps its interpreter")
        })
        .collect();
    let compiled = load_at(policy::ModuleChecks::SkipOnHotPath);
    assert_eq!(interpreted.len(), compiled.len());
    assert!(
        !compiled.is_empty(),
        "this repository enables mediated policy"
    );
    let interpreted_ids: Vec<&str> = compiled
        .iter()
        .filter(|bundle| !bundle.is_bytecode())
        .map(policy::Bundle::id)
        .collect();
    assert!(
        interpreted_ids.is_empty(),
        "every mediated bundle here compiles to bytecode; these fell back to the \
         interpreter, so the hot path still parses them per call: {interpreted_ids:?}"
    );
    let calls = [
        "{}".to_owned(),
        batten_facts::json::json!({"call": {
            "tool": "Bash", "event": "PreToolUse", "operation": "exec",
            "command": "git push --force origin main",
            "programs": ["git"], "segments": [["git", "push", "--force", "origin", "main"]],
        }})
        .to_string(),
        batten_facts::json::json!({"call": {
            "tool": "Edit", "event": "PreToolUse", "operation": "write",
            "writes": ["batten.toml"], "arguments": {"file_path": "batten.toml"},
        }})
        .to_string(),
        batten_facts::json::json!({"call": {
            "tool": "Agent", "event": "PreToolUse", "operation": "spawn",
            "arguments": {"prompt": "x", "subagent_type": "Explore"},
        }})
        .to_string(),
    ];
    // EVERY MODULE'S OWN CASE INPUTS, NOT ONLY THE FIXED CALLS ABOVE (#1276).
    // The fixed calls never reached the input that split the two evaluators
    // over an undefined helper (CLOUD-2696); a module's cases are the inputs
    // its author proved decisions over, so they are the ones both must agree on.
    for (left, right) in interpreted.iter().zip(&compiled) {
        assert_eq!(left.id(), right.id());
        let cases = policy::case_inputs(left)
            .unwrap_or_else(|| panic!("{}: its case inputs are readable", left.id()));
        // A corpus that collected nothing compares nothing, so a collector that
        // silently stopped reading `with input as` fails here rather than
        // passing.
        let writes_cases = left.modules().iter().any(|module| {
            batten::fsio::stream::source_text(repo.join(module.path()))
                .is_ok_and(|text| text.contains("with input as"))
        });
        assert!(
            !writes_cases || !cases.is_empty(),
            "{}: its `with input as` cases reach the comparison",
            left.id()
        );
        for input in calls.iter().chain(&cases) {
            assert_eq!(
                decided(right, input),
                decided(left, input),
                "{} over {input}",
                left.id()
            );
        }
    }
}
