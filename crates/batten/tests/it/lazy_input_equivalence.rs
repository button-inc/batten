//! A lazy input document decides as the eager one does, for every committed
//! module (CLOUD-2904).
//!
//! The call document builds a costly `input.call` key or an `input.facts` key
//! only when a module's recorded read set names it (`hook::CallWants`). A read
//! set that left out a key the module reads would decide over it undefined and
//! silently, so this case judges every committed mediated-call module over a
//! fixed set of calls twice, once over the eager document and once over the
//! lazy one, and requires the same verdict. It loads the whole committed
//! policy, so it is the whole-tree half, run by the `tree-gates` step.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// Calls that reach the costly keys: programs, task programs, step programs,
/// a wrapper, a write, a push and a plain read.
const CALLS: &[&str] = &[
    "git push origin HEAD",
    "mise run land",
    "mise exec -- gh pr merge 1",
    "python3 tools/x.py && rm -rf build",
    "cargo nextest run -p batten",
    "echo hi > notes.txt",
    "ls -la",
    "batten land lap --hold",
];

fn payload(command: &str) -> String {
    batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": command },
    })
    .to_string()
}

#[test]
#[ignore = "whole-tree: the `tree-gates` step runs it at verify (CLOUD-2904)"]
fn every_committed_module_decides_alike_over_the_lazy_document_over_the_tree() {
    let root = common::at_root(".");
    let resolved = batten::loader::resolve::resolve(
        &batten::loader::config::ParseCache::off(),
        &root,
        &batten::loader::resolve::Overrides::default(),
    )
    .expect("the committed config resolves");
    let rows: Vec<batten::config_model::Rule> = resolved
        .rules
        .iter()
        .filter(|rule| {
            rule.kind == batten::config_model::RuleKind::Policy
                && rule.scope == batten::preset_catalog::RuleScope::MediatedCall
        })
        .cloned()
        .collect();
    assert!(
        !rows.is_empty(),
        "the committed config enables mediated modules"
    );
    let bundles = batten::policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
        ),
        &root,
        &rows,
        batten::policy::Vocabulary::EMPTY,
        batten::policy::ModuleChecks::SkipOnHotPath,
        None,
    )
    .expect("the committed modules load");
    let stop = batten::stop::StopFacts::default();
    let facts = batten::hook::Facts::none(&stop);
    let mut split = Vec::new();
    for command in CALLS {
        let envelope =
            batten::hook::decode(batten::config_model::Harness::ClaudeCode, &payload(command))
                .expect("the payload decodes");
        let eager = batten::hook::module_input(&envelope, &facts).expect("the eager document");
        for bundle in &bundles {
            let lazy = batten::hook::module_input_for(&envelope, &facts, [bundle])
                .expect("the lazy document");
            let over_eager = format!("{:?}", batten::policy::deny(bundle, &eager));
            let over_lazy = format!("{:?}", batten::policy::deny(bundle, &lazy));
            if over_eager != over_lazy {
                split.push(format!("{} over `{command}`", bundle.id()));
            }
        }
    }
    assert!(
        split.is_empty(),
        "a lazy document decided differently: {split:?}"
    );
}
