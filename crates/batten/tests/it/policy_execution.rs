//! Every policy module decides on bytecode, on every surface, and says so (#1276).
//!
//! **THE REGRESSION THIS EXISTS FOR WAS SILENT.** `check` and `enforce` loaded
//! every bundle with `ModuleChecks::Run`, and `compile_for` only offered the
//! bytecode cache to `ModuleChecks::SkipOnHotPath`, so every bundle the lap
//! evaluated ran on regorus's tree-walking interpreter. Nothing recorded it:
//! the lap's live half was measured at 824 s with 84% of its samples in the
//! interpreter before anyone asked which evaluator ran.
//!
//! So the evaluator is now a value ([`policy::Execution`]), an interpreted
//! bundle always carries its [`policy::Fallback`], and these cases hold it:
//!
//! - every `[[rule]] kind = "policy"` row this repository declares, loaded at
//!   each of the three [`policy::ModuleChecks`] — `Run` is `check`/`enforce`
//!   (both halves), `RunOverSelection` is `check --rule`, `SkipOnHotPath` is
//!   the hook's adjudication and `state record` — decides on bytecode;
//! - every module every shipped preset carries, at every scope and provider it
//!   selects on, decides on bytecode;
//! - the binary's own `check` and `enforce` halves report, on `-vv`, that no
//!   verdict ran on the interpreter.
//!
//! THERE IS NO EXEMPTION LIST. Four bundles once decided on the interpreter
//! because regorus 0.15's bytecode answers two constructs wrongly — a keyed
//! partial set (`f[k] contains v`) and an `else` after a body that iterates —
//! and each module was rewritten into a form that compiles alike instead. A
//! module using either construct is still refused bytecode by batten
//! ([`Fallback::KeyedPartialSet`], [`Fallback::RuleElse`]), so it fails here: the
//! fix is the module's spelling, never a list entry.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use crate::policy_rows;

use batten::config_model::Rule;
use batten::policy::{self, Execution, Fallback, ModuleChecks};
use batten::preset_catalog::RuleScope;

/// Every bundle in `bundles` that did not land on bytecode, as one line each.
fn interpreted(label: &str, bundles: &[policy::Bundle]) -> Vec<String> {
    bundles
        .iter()
        .filter_map(|bundle| match bundle.execution() {
            Execution::Bytecode { .. } => None,
            Execution::Interpreted(why) => Some(format!(
                "{label}: {} on the interpreter ({}): {}",
                bundle.id(),
                why.as_str(),
                bundle.fallback_detail().unwrap_or("no detail")
            )),
        })
        .collect()
}

/// Fail on any interpreted bundle: none is exempt.
fn hold(found: &[String]) {
    assert!(
        found.is_empty(),
        "these policy bundles decide on the tree-walking interpreter; rewrite each \
         module into a form the bytecode compiles alike:\n{}",
        found.join("\n")
    );
}

/// The whole set loads under `Run`, the one mode whose checks read every row
/// at once (the registry and the collapse), and every bundle it builds decides
/// on bytecode. What each row decides at every load is [`row_at_every_load`]'s,
/// one case per row (CLOUD-2904).
#[test]
fn the_whole_policy_set_loads_under_run_on_bytecode() {
    let (repo, resolved) = policy_rows::resolved();
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &repo,
        &resolved.rules,
        policy_rows::vocabulary(&resolved),
        ModuleChecks::Run,
        None,
    )
    .unwrap_or_else(|err| panic!("this repository's policy loads: {err}"));
    assert!(
        bundles.len() >= 50,
        "the repository's policy rows reach the load: {}",
        bundles.len()
    );
    hold(&interpreted("Run", &bundles));
}

/// Every bundle whose read of a document half it is GIVEN could not be named:
/// such a bundle has every key of that half built for it, whether it reads one
/// or none. A mediated row is given the call and its facts, a tree row the tree.
fn unnamed_reads(bundles: &[policy::Bundle], rules: &[Rule]) -> Vec<String> {
    let mediated: std::collections::BTreeSet<&str> = rules
        .iter()
        .filter(|rule| rule.scope == RuleScope::MediatedCall)
        .map(|rule| rule.id.as_str())
        .collect();
    bundles
        .iter()
        .flat_map(|bundle| {
            let halves = if mediated.contains(bundle.id()) {
                vec![
                    ("call", bundle.call_reads()),
                    ("facts", bundle.fact_reads()),
                ]
            } else {
                vec![("tree", bundle.tree_reads())]
            };
            halves
                .into_iter()
                .filter(|(_, reads)| *reads == policy::Reads::Opaque)
                .map(|(half, _)| format!("{}: {half}", bundle.id()))
        })
        .collect()
}

/// The rows whose module hands `input` or `input.call` whole to a function, so
/// which of its keys it reads is not yet named (owed, plan S6). This list only
/// shrinks: a row on it that names its reads fails the case too.
const HANDED_WHOLE: [&str; 5] = [
    "lease carry blocked: call",
    "plan write refused: call",
    "plan write refused: facts",
    "program grant now: call",
    "tool install pending: call",
];

/// KEYS BUILT == KEYS READ (`mem:doctrine/design-invariants` 3), for every
/// policy this repository enables: a fact no module reads is never built, which
/// holds only where each module's reads can be named.
///
/// Fails by: a module binding `input.tree`, `input.call` or `input.facts` whole,
/// or indexing one by a value it computes.
#[test]
fn every_enabled_policy_names_what_it_reads() {
    let (repo, resolved) = policy_rows::resolved();
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &repo,
        &resolved.rules,
        policy_rows::vocabulary(&resolved),
        ModuleChecks::Run,
        None,
    )
    .unwrap_or_else(|err| panic!("this repository's policy loads: {err}"));
    let mut unnamed = unnamed_reads(&bundles, &resolved.rules);
    unnamed.sort();
    assert_eq!(
        unnamed, HANDED_WHOLE,
        "read the keys by name, so only they are built"
    );
}

/// Every policy row has a [`row_at_every_load`] case.
#[test]
fn every_row_has_a_slot() {
    let (_, resolved) = policy_rows::resolved();
    policy_rows::hold_slots(policy_rows::rows(&resolved).len(), "policy rows");
}

/// One case per policy row: [`row_at_every_load`] over the row at that slot.
mod every_repository_policy_row_decides_on_bytecode_at_every_load {
    crate::policy_rows::per_row!(super::row_at_every_load);
}

/// The policy row at `slot`, loaded twice per mode: the first load may
/// compile, every later one must read the entry the first wrote; none may
/// fall back. `RunOverSelection` stands for `Run` here: the two build each
/// bundle alike and differ only in the whole-set checks, which
/// `the_whole_policy_set_loads_under_run_on_bytecode` holds.
fn row_at_every_load(slot: usize) {
    let (repo, resolved) = policy_rows::resolved();
    let Some(row) = policy_rows::rows(&resolved).get(slot).copied() else {
        return;
    };
    let vocabulary = policy_rows::vocabulary(&resolved);
    let mut found = Vec::new();
    let mut compiled = Vec::new();
    for (load, checks) in [
        ModuleChecks::RunOverSelection,
        ModuleChecks::RunOverSelection,
        ModuleChecks::SkipOnHotPath,
        ModuleChecks::RunOverSelection,
    ]
    .into_iter()
    .enumerate()
    {
        let bundles = policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::disk::Disk,
            ),
            &repo,
            std::slice::from_ref(row),
            vocabulary,
            checks,
            None,
        )
        .unwrap_or_else(|err| panic!("{checks:?}: `{}` loads: {err}", row.id));
        assert!(
            !bundles.is_empty(),
            "{checks:?}: `{}` reaches the load",
            row.id
        );
        found.extend(interpreted(&format!("{checks:?}"), &bundles));
        if load > 0 {
            compiled.extend(
                bundles
                    .iter()
                    .filter(|bundle| bundle.execution() == Execution::Bytecode { cached: false })
                    .map(|bundle| format!("{checks:?} (load {load}): {}", bundle.id())),
            );
        }
    }
    hold(&found);
    assert!(
        compiled.is_empty(),
        "a load after the first compiled its program rather than reading the cached \
         entry:\n{}",
        compiled.join("\n")
    );
}

/// The case inputs a module's own cases rarely write: every path it reads set
/// to `null`, and removed, in each of its first three cases (#1276). A builtin
/// over a null or absent fact is where the two evaluators part — `concat("",
/// [input.facts["land-live"], "/"])` over `null` faulted the bytecode's whole
/// bundle where the interpreter read the call as undefined.
fn hollowed(cases: &[String], paths: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for case in cases.iter().take(3) {
        let Ok(document) = batten_facts::json::from_str::<batten_facts::json::Value>(case) else {
            continue;
        };
        for path in paths {
            let segments: Vec<&str> = path.split('.').collect();
            // NULL ONLY WHERE THE ENGINE CAN HAND ONE OVER: a fact is `null`
            // when its producer reported none (`land-live`), while the call and
            // tree documents never carry a null where a module reads a value.
            // Absent is possible everywhere. Measured: nulling every read path
            // split 84 bundles on shapes no engine input takes.
            let nullable = path.starts_with("facts.");
            for absent in [false, true] {
                if !absent && !nullable {
                    continue;
                }
                let mut changed = document.clone();
                let mut at = &mut changed;
                for segment in &segments[..segments.len() - 1] {
                    if !at.is_object() {
                        *at = batten_facts::json::json!({});
                    }
                    at = at
                        .as_object_mut()
                        .expect("an object")
                        .entry((*segment).to_owned())
                        .or_insert_with(|| batten_facts::json::json!({}));
                }
                let Some(map) = at.as_object_mut() else {
                    continue;
                };
                let last = segments[segments.len() - 1].to_owned();
                if absent {
                    map.remove(&last);
                } else {
                    map.insert(last, batten_facts::json::Value::Null);
                }
                out.push(changed.to_string());
            }
        }
    }
    out
}

/// What a gate reads off a bundle for `input`: its violations.
fn verdicts(bundle: &policy::Bundle, input: &str) -> String {
    format!("{:?}", policy::deny(bundle, input))
}

/// Every repository policy row, and every module every shipped preset carries
/// at each selection it answers to, answers alike on bytecode and on its own
/// interpreter, over the inputs its own cases prove decisions over (#1276).
///
/// `policy_cache` holds this for the mediated rows, which were the only ones
/// on bytecode; every tree row moved onto it here, so every row is compared.
/// The presets are compared beside them because a consumer gets a preset this
/// repository may not enable, and it decides on the same bytecode.
/// Fails by: a construct the bytecode compiler reads differently from the
/// interpreter, which would change a verdict `check` or `enforce` reports.
///
/// ONE CASE PER ROW AND PER PRESET SELECTION (CLOUD-2904): the loop over all
/// of them ran past nextest's kill in one process. The corpus floor the loop
/// summed is held per bundle instead: a module that writes `with input as`
/// yields case inputs, so a collector that stopped reading them fails on the
/// first such row rather than only once the sum drops.
///
/// AND IN TWO HALVES (CLOUD-2904): the even-indexed inputs in one case, the
/// odd-indexed in another, since one row's inputs on both evaluators ran past
/// the kill alone; together the two halves compare every input.
mod every_repository_policy_row_answers_alike_on_bytecode_and_the_interpreter {
    crate::policy_rows::per_row!(super::row_answers_alike_even);
}

/// The odd-indexed half of each row's inputs.
mod every_repository_policy_row_answers_alike_over_its_odd_inputs {
    crate::policy_rows::per_row!(super::row_answers_alike_odd);
}

/// One case per preset selection: [`preset_answers_alike`] at that slot.
mod every_preset_selection_answers_alike_on_bytecode_and_the_interpreter {
    crate::policy_rows::per_row!(super::preset_answers_alike);
}

/// The even-indexed half of the row at `slot`.
fn row_answers_alike_even(slot: usize) {
    row_answers_alike(slot, 0);
}

/// The odd-indexed half of the row at `slot`.
fn row_answers_alike_odd(slot: usize) {
    row_answers_alike(slot, 1);
}

/// The shipped presets' selections reach the comparison, each with a slot.
#[test]
fn the_preset_selections_reach_the_comparison() {
    let count = preset_rows().len();
    assert!(
        count >= 20,
        "the shipped presets' selections reach the comparison: {count}"
    );
    policy_rows::hold_slots(count, "preset selections");
}

/// One row per `(preset, scope, provider)` selection a shipped preset answers
/// to, in catalog order: what a preset slot judges.
fn preset_rows() -> Vec<Rule> {
    let mut rows = Vec::new();
    for preset in batten::preset_catalog::MANIFESTS {
        for (scope, provider) in selections(preset) {
            rows.push(
                batten_facts::json::from_value(batten_facts::json::json!({
                    "id": format!("preset {} {} {}", preset.name, scope.as_str(), provider.unwrap_or("none")),
                    "kind": "policy",
                    "scope": scope.as_str(),
                    "preset": preset.name,
                    "provider": provider,
                    "severity": "deny",
                }))
                .expect("a preset row the loader accepts"),
            );
        }
    }
    rows
}

/// The preset selection at `slot`, loaded in a repository of its own, as
/// `Run` loads one.
fn preset_bundles(slot: usize, label: &str) -> Option<Vec<policy::Bundle>> {
    common::scratch_state_root();
    let row = preset_rows().into_iter().nth(slot)?;
    // A REPOSITORY OF ITS OWN (CLOUD-2904): a bare scratch directory let a
    // preset's load discover upward into this checkout.
    let root = common::scratch(label);
    common::init_repo(&root);
    // A selection with nothing in it is the loader's refusal to make.
    policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &root,
        &[row],
        policy::Vocabulary::EMPTY,
        ModuleChecks::Run,
        None,
    )
    .ok()
}

/// The repository row at `slot` answers alike on both evaluators, over the
/// inputs whose index is `half` modulo 2.
fn row_answers_alike(slot: usize, half: usize) {
    let (repo, resolved) = policy_rows::resolved();
    let Some(row) = policy_rows::rows(&resolved).get(slot).copied() else {
        return;
    };
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &repo,
        std::slice::from_ref(row),
        policy_rows::vocabulary(&resolved),
        ModuleChecks::RunOverSelection,
        None,
    )
    .unwrap_or_else(|err| panic!("`{}` loads: {err}", row.id));
    answers_alike(Some(&repo), &bundles, Some(half));
}

/// The preset selection at `slot` answers alike on both evaluators.
fn preset_answers_alike(slot: usize) {
    if let Some(bundles) = preset_bundles(slot, "policy-execution-preset-parity") {
        answers_alike(None, &bundles, None);
    }
}

/// Every bytecode bundle in `bundles` decides alike on bytecode and on its
/// own interpreter over `{}`, its cases' inputs and their hollowed forms:
/// every one, or with `half`, those whose index is `half` modulo 2.
/// Under `repo`, a module whose text writes `with input as` must yield case
/// inputs.
fn answers_alike(repo: Option<&std::path::Path>, bundles: &[policy::Bundle], half: Option<usize>) {
    let mut split = Vec::new();
    for bundle in bundles {
        if !bundle.is_bytecode() {
            continue;
        }
        let interpreted = bundle
            .as_interpreted()
            .expect("a checked load keeps its interpreter");
        let cases = policy::case_inputs(&interpreted)
            .unwrap_or_else(|| panic!("{}: its case inputs are readable", bundle.id()));
        if let Some(repo) = repo {
            let writes_cases = bundle.modules().iter().any(|module| {
                batten::fsio::stream::source_text(repo.join(module.path()))
                    .is_ok_and(|text| text.contains("with input as"))
            });
            assert!(
                !writes_cases || !cases.is_empty(),
                "{}: its `with input as` cases reach the comparison",
                bundle.id()
            );
        }
        let hollowed = hollowed(&cases, &policy::input_paths(&interpreted));
        for (_, input) in std::iter::once("{}".to_owned())
            .chain(cases)
            .chain(hollowed)
            .enumerate()
            .filter(|(at, _)| half.is_none_or(|half| at % 2 == half))
        {
            let (left, right) = (verdicts(bundle, &input), verdicts(&interpreted, &input));
            if left != right {
                let shown: String = input.chars().take(300).collect();
                split.push(format!(
                    "{}: bytecode {left}\n  interpreter {right}\n  over {shown}",
                    bundle.id()
                ));
                break;
            }
        }
    }
    assert!(
        split.is_empty(),
        "bytecode and the interpreter decide differently:\n{}",
        split.join("\n")
    );
}

/// Localise each parity split to the rules that introduce it. A diagnostic,
/// run with `--run-ignored only`: it fails naming, per split bundle, every
/// rule whose value differs between the engines (`policy::rule_splits`).
#[test]
#[ignore = "a diagnostic for a parity split, run by hand"]
fn localise_parity_splits() {
    let (repo, resolved) = policy_rows::resolved();
    let vocabulary = policy_rows::vocabulary(&resolved);
    let data = batten::pattern::data_document(&resolved.patterns);
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &repo,
        &resolved.rules,
        vocabulary,
        ModuleChecks::Run,
        None,
    )
    .expect("this repository's policy loads");
    let mut localised = Vec::new();
    for bundle in bundles.iter().filter(|b| b.is_bytecode()) {
        let interpreted = bundle.as_interpreted().expect("kept");
        let cases = policy::case_inputs(&interpreted).unwrap_or_default();
        for input in std::iter::once("{}".to_owned()).chain(cases) {
            if verdicts(bundle, &input) != verdicts(&interpreted, &input) {
                localised.push(format!("== {}", bundle.id()));
                localised.extend(
                    policy::rule_splits(&interpreted, &data, &input)
                        .into_iter()
                        .map(|split| format!("  {split}")),
                );
                break;
            }
        }
    }
    assert!(localised.is_empty(), "{}", localised.join("\n"));
}

/// Every `(scope, provider)` selection `preset` answers to: no provider, and
/// each provider one of its modules reads.
fn selections(preset: &batten::preset_catalog::Manifest) -> Vec<(RuleScope, Option<&str>)> {
    let mut out = Vec::new();
    for scope in RuleScope::ALL {
        let at: Vec<_> = preset
            .modules
            .iter()
            .filter(|module| module.scope == *scope)
            .collect();
        if at.is_empty() {
            continue;
        }
        let mut providers: Vec<Option<&str>> = vec![None];
        for module in &at {
            if let Some(reads) = module.provider
                && !providers.contains(&Some(reads))
            {
                providers.push(Some(reads));
            }
        }
        out.extend(providers.into_iter().map(|provider| (*scope, provider)));
    }
    out
}

#[test]
fn every_shipped_preset_module_decides_on_bytecode() {
    common::scratch_state_root();
    // A REPOSITORY OF ITS OWN (CLOUD-2904), as `policy-execution-preset-parity`.
    let root = common::scratch("policy-execution-presets");
    common::init_repo(&root);
    let mut found = Vec::new();
    let mut modules = 0;
    for preset in batten::preset_catalog::MANIFESTS {
        for (scope, provider) in selections(preset) {
            let id = format!(
                "preset {} {} {}",
                preset.name,
                scope.as_str(),
                provider.unwrap_or("none")
            );
            let row: Rule = batten_facts::json::from_value(batten_facts::json::json!({
                "id": id,
                "kind": "policy",
                "scope": scope.as_str(),
                "preset": preset.name,
                "provider": provider,
                "severity": "deny",
            }))
            .expect("a preset row the loader accepts");
            // A selection with nothing in it is the loader's refusal to make,
            // not this case's: no module, nothing to evaluate.
            let Ok(bundles) = policy::load(
                (
                    &batten_ambient::host::HostEnv::default(),
                    &std::sync::Arc::default(),
                    &batten_facts::unit_store::OnDisk,
                    &batten::fsio::disk::Disk,
                ),
                &root,
                &[row],
                policy::Vocabulary::EMPTY,
                ModuleChecks::SkipOnHotPath,
                None,
            ) else {
                continue;
            };
            modules += bundles.iter().map(|b| b.modules().len()).sum::<usize>();
            found.extend(interpreted(&id, &bundles));
        }
    }
    // 56 measured on #1276; the floor sits just under it, so a selection that
    // silently stopped loading fails here rather than passing on nothing.
    assert!(
        modules >= 50,
        "the shipped presets' modules reach the load: {modules}"
    );
    hold(&found);
}

/// A tree-scope module, in a repository the binary runs in. It decides nothing
/// on any tree; the case is about which evaluator ran it, not what it found.
const PROBE: &str = r#"package batten.probe

import rego.v1

rules contains "probe run never"

violation contains {"rule": "probe run never", "verdict": "probe run never"} if {
	input.tree["git-head"] == "a head no repository has"
}
"#;

const PROBE_ROWS: &str = r#"
[[rule]]
id = "probe tree"
kind = "policy"
scope = "tree"
module = "probe.rego"
severity = "deny"

[[verdict]]
id = "probe run never"
gloss = "the fixture's row, which no tree satisfies"
class = "A fixture predicate that never fires, so the case reads only its evaluator."

[[verdict.route]]
id = "probe fix never"
kind = "command"
target = "nothing: the fixture never refuses"
"#;

#[test]
fn check_and_both_enforce_halves_report_no_interpreted_verdict() {
    let dir = common::Fixture::new("policy-execution-cli")
        .config(&format!("version = 1\n{PROBE_ROWS}"))
        .file("probe.rego", PROBE)
        .git()
        .base_commit()
        .build();
    // The probe reads `git-head`, so it is a live row: the tree half evaluates
    // no verdict, and says so with a zero census rather than none.
    for (args, evaluates) in [
        (&["check", "-vv"][..], true),
        (&["enforce", "--half", "tree", "-vv"], false),
        (&["enforce", "--half", "live", "-vv"], true),
        (&["enforce", "-vv"], true),
    ] {
        let output = common::run(&dir, args);
        let said = common::stderr(&output);
        let total = said
            .lines()
            .find(|line| line.contains("policy evaluator:") && line.contains("bytecode"))
            .unwrap_or_else(|| panic!("{args:?} prints the evaluator census on -vv: {said}"));
        assert!(
            total.contains(" 0 interpreted evaluation(s)"),
            "{args:?}: a verdict ran on the interpreter: {said}"
        );
        assert_eq!(
            !total.contains(" 0 bytecode evaluation(s)"),
            evaluates,
            "{args:?}: the probe's verdict was evaluated on bytecode where the half runs it: \
             {said}"
        );
    }
}

/// The census counts each verdict evaluation against the evaluator that ran it,
/// and an interpreter-only bundle names why.
#[test]
fn a_verdict_evaluation_is_counted_against_its_evaluator() {
    let sources = vec![(String::from("probe.rego"), String::from(PROBE))];
    let bundle = policy::compile("census probe", &sources, &batten_facts::json::json!({}))
        .expect("the probe compiles");
    assert_eq!(
        bundle.execution(),
        Execution::Interpreted(Fallback::NotOffered)
    );
    let _ = policy::deny(&bundle, "{}");
    let count = bundle
        .census()
        .counts()
        .into_iter()
        .find(|(id, how, _)| {
            id == "census probe" && *how == Execution::Interpreted(Fallback::NotOffered)
        })
        .map(|(_, _, count)| count);
    assert_eq!(
        count,
        Some(1),
        "one interpreted evaluation, with its reason"
    );
}

/// Each run's load counts into that run's census and no other (AU30): two
/// runs load the same row, only the first evaluates, and the second's census
/// stays empty while the first's holds its evaluation.
///
/// Fails by: the census held by the process rather than the run, or a load
/// leaving its bundles counting into one of their own.
#[test]
fn a_runs_census_counts_only_its_own_loads() {
    use batten::fsio::files::FilesAt as _;

    let files = batten::fsio::memory::Memory::new();
    let root = files.scratch("census-per-run");
    files.create_dir_all_at(&root).expect("an in-memory root");
    files
        .replace_at(root.join("probe.rego"), PROBE)
        .expect("the probe is written in memory");
    let row: batten::config_model::Rule =
        batten_facts::json::from_value(batten_facts::json::json!({
            "id": "census run probe",
            "kind": "policy",
            "scope": "mediated_call",
            "module": "probe.rego",
            "severity": "deny",
        }))
        .expect("a policy row the loader accepts");
    let load = |census: &std::sync::Arc<policy::Census>| {
        policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                census,
                &batten_facts::unit_store::InMemory::default(),
                &files,
            ),
            &root,
            std::slice::from_ref(&row),
            policy::Vocabulary::EMPTY,
            ModuleChecks::SkipOnHotPath,
            None,
        )
        .unwrap_or_else(|err| panic!("the probe loads from memory: {err}"))
    };
    let (first, second) = (
        std::sync::Arc::<policy::Census>::default(),
        std::sync::Arc::<policy::Census>::default(),
    );
    let evaluated = load(&first);
    let _idle = load(&second);
    let _ = policy::deny(&evaluated[0], "{}");
    assert_eq!(
        first
            .counts()
            .iter()
            .map(|(_, _, count)| count)
            .sum::<usize>(),
        1,
        "the evaluating run's census holds its one evaluation: {:?}",
        first.counts()
    );
    assert!(
        second.counts().is_empty(),
        "the other run's census holds nothing: {:?}",
        second.counts()
    );
}

/// The probe, carrying its own cases: each writes a `with`, the construct the
/// bytecode compiler refuses and `policy test` desugars (#1276).
const SUITE_PROBE: &str = r#"package batten.probe

import rego.v1

rules contains "probe run never"

violation contains {"rule": "probe run never", "verdict": "probe run never"} if {
	input.tree["git-head"] == "a head no repository has"
}

test_the_probe_fires_on_the_head_it_names if {
	some v in violation with input as {"tree": {"git-head": "a head no repository has"}}
	v.verdict == "probe run never"
}

test_the_probe_is_silent_on_any_other_head if {
	count(violation) == 0 with input as {"tree": {"git-head": "a head"}}
}
"#;

/// `policy test` decides every case on bytecode, and its `-vv` census says so:
/// zero interpreted evaluations, the cases' own counted on bytecode (#1276).
///
/// Fails by: a case run on the tree-walking interpreter, which every case was
/// until the suite program existed — `policy test` evaluated each `test_` rule
/// on the coverage interpreter and printed no census at all.
#[test]
fn policy_test_reports_no_interpreted_case() {
    let dir = common::Fixture::new("policy-execution-suite")
        .config(&format!("version = 1\n{PROBE_ROWS}"))
        .file("probe.rego", SUITE_PROBE)
        .git()
        .base_commit()
        .build();
    // Twice: the first run compiles the suite program, the second reads it.
    for _ in 0..2 {
        let output = common::run(&dir, &["policy", "test", "-vv"]);
        let said = common::stderr(&output);
        assert!(
            output.status.success(),
            "the probe's two cases pass: {}{said}",
            common::stdout(&output)
        );
        let total = said
            .lines()
            .find(|line| line.contains("policy evaluator:") && line.contains("bytecode"))
            .unwrap_or_else(|| panic!("`policy test -vv` prints the evaluator census: {said}"));
        assert!(
            total.contains(" 0 interpreted evaluation(s)"),
            "a case ran on the interpreter: {said}"
        );
        assert!(
            total.contains(" 2 bytecode evaluation(s)"),
            "both cases decided on bytecode: {said}"
        );
    }
}

/// Every case of every repository policy row and shipped preset decides alike
/// on the suite program and on the interpreter, and none is left off bytecode
/// (#1276).
///
/// Fails by: a desugared `with` that reads a rule under the wrong context, or
/// a case the desugaring cannot express, which would decide on the
/// interpreter.
mod every_policy_case_decides_alike_on_bytecode_and_the_interpreter {
    crate::policy_rows::per_row!(super::row_cases_alike);
}

/// One case per preset selection: [`preset_cases_alike`] at that slot.
mod every_preset_case_decides_alike_on_bytecode_and_the_interpreter {
    crate::policy_rows::per_row!(super::preset_cases_alike);
}

/// THE RESIDUE STILL ON THE INTERPRETER, PER BUNDLE, AND IT ONLY SHRINKS
/// (#1276). 216 measured when the suite program landed: a helper writing its
/// own `with` (109), a `with` in a nested query (37), a case defined twice
/// (26), a `with` term reading a variable bound under `with` (24), a function
/// reading the input under `with` (15), three bundles with no expressible
/// case. 213 once the `ntia`, `obligations-bound` and `perf-assert` cases were
/// respelled to write their own `with`. Split per bundle when the case split
/// per row (CLOUD-2904): each entry is that bundle's ceiling, a bundle not
/// listed has none left, and the entries sum to the old total. Each is a
/// desugaring still to write, or a case to respell; lower an entry with its
/// count.
const RESIDUE: &[(&str, usize)] = &[
    ("bound grade other", 13),
    ("branch watch loose", 1),
    ("call ask loose", 11),
    ("commit write loose", 2),
    ("gate run twice", 2),
    ("grant check other", 1),
    ("hook wire missing", 1),
    ("issue file other", 1),
    ("issue state other", 9),
    ("job check other", 1),
    ("job spelling wrong", 4),
    ("lane declare missing", 7),
    ("memory point missing", 1),
    ("path edit unsafe", 3),
    ("plan check first", 1),
    ("plan write refused", 9),
    ("preset ci-hygiene tree github-actions", 4),
    ("preset ci-signal tree github-actions", 13),
    ("preset ci-signal tree none", 12),
    ("preset claude-code-cloud mediated_call none", 9),
    ("preset claude-code-cloud tree none", 1),
    ("preset claude-code-plan mediated_call none", 1),
    ("preset landing-loop tree none", 7),
    ("preset linear-history mediated_call none", 2),
    ("preset shell-hygiene tree none", 32),
    ("preset tracker-hygiene tree none", 9),
    ("program measure first", 1),
    ("program measure unread", 1),
    ("shell retire partial", 3),
    ("shell spelling wrong", 32),
    ("suite retire unclear", 1),
    ("tag mint wrong", 1),
    ("task bind undefined", 1),
    ("tool install loose", 1),
    ("tool install pending", 2),
    ("turn ask early", 9),
    ("turn ship unnamed", 4),
];

/// The per-bundle ceilings never sum past the total they were split from.
#[test]
fn the_residue_ceilings_sum_within_the_total() {
    let total: usize = RESIDUE.iter().map(|(_, ceiling)| ceiling).sum();
    assert!(total <= 213, "the residue ceilings sum to {total} > 213");
}

/// The cases of the repository row at `slot` decide alike.
fn row_cases_alike(slot: usize) {
    let (repo, resolved) = policy_rows::resolved();
    let Some(row) = policy_rows::rows(&resolved).get(slot).copied() else {
        return;
    };
    let bundles = policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
        ),
        &repo,
        std::slice::from_ref(row),
        policy_rows::vocabulary(&resolved),
        ModuleChecks::RunOverSelection,
        None,
    )
    .unwrap_or_else(|err| panic!("`{}` loads: {err}", row.id));
    cases_alike(&bundles);
}

/// The cases of the preset selection at `slot` decide alike.
fn preset_cases_alike(slot: usize) {
    if let Some(bundles) = preset_bundles(slot, "policy-execution-preset-cases") {
        cases_alike(&bundles);
    }
}

/// Every case of every bundle in `bundles` decides alike on the suite program
/// and on the interpreter, and no bundle leaves more cases on the interpreter
/// than its [`RESIDUE`] entry.
fn cases_alike(bundles: &[policy::Bundle]) {
    for bundle in bundles {
        let (off, splits): (Vec<String>, Vec<String>) = policy::suite_splits(bundle, "{}")
            .into_iter()
            .partition(|line| !line.contains(": bytecode "));
        assert!(
            splits.is_empty(),
            "these cases decide differently on bytecode and on the interpreter:\n{}",
            splits.join("\n")
        );
        let ceiling = RESIDUE
            .iter()
            .find(|(id, _)| *id == bundle.id())
            .map_or(0, |(_, ceiling)| *ceiling);
        assert!(
            off.len() <= ceiling,
            "RESIDUE {:?} {}: a case left bytecode for the interpreter ({} > {ceiling}):\n{}",
            bundle.id(),
            off.len(),
            off.len(),
            off.join("\n")
        );
    }
}
