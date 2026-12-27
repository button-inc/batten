//! The compiled-policy cache is shared ACROSS PROCESSES (CLOUD-2904): nextest
//! runs every case in a process of its own, so a cache only one process can
//! read would leave every case compiling its module cold. Two child processes
//! decide one module through the shared cache; the first compiles it and the
//! second compiles nothing, at the hot path's load and at a checked one.
//!
//! Its own module, not `policy_cache`'s: it spawns this test binary twice, and
//! a spawn is not a 10 ms case.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use batten::capture::Streamed as _;

use batten::policy;

/// The fixture root a child loads, handed down by the parent.
const ROOT: &str = "BATTEN_TEST_SHARED_CACHE_ROOT";

/// The marker a child prints its engine count after.
const ENGINES: &str = "ENGINES=";

/// A mediated row registering the fixture's one module.
fn row(id: &str) -> batten::config_model::Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": id,
        "kind": "policy",
        "scope": "mediated_call",
        "module": "shared.rego",
        "severity": "deny",
    }))
    .expect("a policy row the loader accepts")
}

/// One module refusing a write, its text unique to `tag` so the parent's first
/// child is the first process ever to compile it.
fn module(tag: &str) -> String {
    format!(
        "package batten.shared\n\nimport rego.v1\n\n# run {tag}\n\nrules contains \"shared probe\"\n\n\
         violation contains {{\"rule\": \"shared probe\", \"verdict\": \"shared probe\"}} if {{\n\
         \tinput.call.operation == \"write\"\n}}\n"
    )
}

/// Run the child over `root` in a fresh process: how many engines it built.
fn engines_in_a_fresh_process(root: &std::path::Path) -> usize {
    let output = batten_ambient::process::command(&batten_ambient::process::Program::Engine(
        std::env::current_exe().expect("this test binary"),
    ))
    .args([
        "policy_cache_shared::child_loads_the_module",
        "--exact",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ])
    .env(ROOT, root)
    .streamed_output()
    .expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "the child loads the module: {stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
        .lines()
        .find_map(|line| line.split(ENGINES).nth(1))
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or_else(|| panic!("the child reports its engine count: {stdout}"))
}

/// Fails by: a cache a second process cannot read, such as one keyed by the
/// process, by the binary's run, or by nothing at all, so every case compiles
/// its module cold.
#[test]
fn a_second_process_deciding_the_module_compiles_nothing() {
    common::scratch_state_root();
    let root = common::scratch("shared-cache");
    common::init_repo(&root);
    let tag = format!(
        "{}-{:?}",
        std::process::id(),
        batten_ambient::clock::real::wall()
    );
    common::write(&root, "shared.rego", &module(&tag));
    let first = engines_in_a_fresh_process(&root);
    assert!(
        first > 0,
        "the first process compiles a module no process has compiled: {first}"
    );
    let second = engines_in_a_fresh_process(&root);
    assert_eq!(
        second, 0,
        "a second process deciding the same module loads it from the shared cache"
    );
}

/// The child: one hot-path and one checked load of the parent's fixture, then
/// its engine count. Run only by the parent above.
#[test]
#[ignore = "a child process of a_second_process_deciding_the_module_compiles_nothing"]
fn child_loads_the_module() {
    let root = std::path::PathBuf::from(
        batten_ambient::host::var(ROOT)
            .map(std::ffi::OsString::from)
            .expect("the parent names the fixture root"),
    );
    common::scratch_state_root();
    let verdicts = common::verdicts(&["shared probe"]);
    let mut engines = 0;
    for checks in [
        policy::ModuleChecks::SkipOnHotPath,
        policy::ModuleChecks::RunOverSelection,
    ] {
        let vocabulary = policy::Vocabulary {
            verdicts: &verdicts,
            ..policy::Vocabulary::EMPTY
        };
        let bundle = policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::files::Disk,
            ),
            &root,
            &[row("shared probe")],
            vocabulary,
            checks,
            None,
        )
        .expect("the fixture loads")
        .remove(0);
        assert!(bundle.is_bytecode(), "{checks:?} decides on bytecode");
        // The bundles this child built, summed: their own counts (AU26).
        engines += bundle.engines();
    }
    // The parent's pipe, unbuffered by libtest under `--nocapture`.
    writeln!(batten::exec::stdout(), "{ENGINES}{engines}").expect("tell the parent");
}
