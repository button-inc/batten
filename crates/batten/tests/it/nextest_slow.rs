//! `policy/nextest-slow.rego` over the COMPILED engine (CLOUD-1571 follow-on).
//!
//! # Why this file exists when the module already has `test_` rules
//!
//! Those are the load-time tier and they pin the PREDICATE. They cannot pin that
//! the engine BUILDS the input the predicate reads: `with input as` fabricates
//! the very shape the engine may be unable to produce, so a module reading a key
//! nothing fills passes its own suite green and enforces nothing.
//!
//! # The absent-file case is the one that earns this file
//!
//! `check read never` shipped with a could-not-look arm that could never
//! fire: its row named a GLOB, and a glob matching zero files leaves the rule
//! SKIPPED rather than evaluated over an empty document, so a branch deleting the
//! subject passed clean. `.config/nextest.toml` is a literal path rather than a
//! glob, which should mean the declared source is still acquired and the refusal
//! still fires — but "should" is exactly what that module also believed.
//! `an_absent_runner_config_is_refused` is what decides it, and only a tier
//! driving the engine over a tree with the file removed can.
//!
//! It doubles as the channel probe `rules/policy-modules.md` prescribes: a clean
//! report and a module that never ran are byte-identical on the decision surface,
//! and a case that reddens when the subject is removed tells them apart.
//!
//! # And the fidelity case drives the REAL committed file
//!
//! `the_committed_config_declares_a_terminating_slow_timeout` scans this
//! repository's own `.config/nextest.toml`. A fixture-only suite would pass over
//! a tree whose slow-test ban had been quietly disarmed, which is the regression
//! this module exists to refuse.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use batten::config_model::Rule;
use batten::rules;

/// The predicate ids the module declares.
const UNBOUNDED: &str = "suite bind missing";
const RAISED: &str = "bound edit refused";
const RETRIED: &str = "suite retry refused";
const UNFILED: &str = "waiver file missing";

/// The committed default bound, so a case adding one line fires only its own arm.
const ARMED: &str =
    "[profile.default]\nslow-timeout = { period = \"10ms\", terminate-after = 1000 }\n";

/// The committed flag count the ratchet holds a run to.
const FLAGGED: &str = "bench/suites/FLAGGED";

/// [`ARMED`] with an override that gives one case the whole machine, citing
/// nothing.
const UNFILED_THREADS: &str = "\n[[profile.default.overrides]]\nfilter = 'test(alone)'\nthreads-required = \"num-test-threads\"\n";

/// The one path the module is anchored on.
const CONFIG: &str = ".config/nextest.toml";

/// `period` with no `terminate-after` only REPORTS. Not a ban.
const REPORT_ONLY: &str = "[profile.default]\nslow-timeout = \"10s\"\n";

/// Above the kill ceiling the module commits to: 10ms x 1500 is 15s against 10s.
const RAISED_BODY: &str =
    "[profile.default]\nslow-timeout = { period = \"10ms\", terminate-after = 1500 }\n";

/// A fixture tree carrying a runner config with `body`, or none at all when
/// `body` is `None`, and a committed flag count.
fn repo(name: &str, body: Option<&str>) -> PathBuf {
    let root = repo_without_count(name, body);
    fs::create_dir_all(root.join("bench/suites")).expect("scratch bench dir");
    fs::write(root.join(FLAGGED), "0\n").expect("write the flag count");
    root
}

/// [`repo`] with no committed flag count.
fn repo_without_count(name: &str, body: Option<&str>) -> PathBuf {
    let root = common::scratch_repo(name);
    fs::create_dir_all(root.join(".config")).expect("scratch config dir");
    if let Some(body) = body {
        fs::write(root.join(CONFIG), body).expect("write the runner config");
    }
    install_module(&root);
    root
}

/// The COMMITTED module, copied rather than re-typed. A fixture carrying its own
/// copy of the predicate would pass while the shipped one was broken, which is
/// the fidelity failure this tier exists to catch.
fn install_module(root: &Path) {
    let source = common::at_root("policy/nextest-slow.rego")
        .canonicalize()
        .expect("the committed module is where the row says it is");
    fs::create_dir_all(root.join("policy")).expect("scratch policy dir");
    fs::copy(source, root.join("policy/nextest-slow.rego")).expect("install committed module");
}

/// The committed row's shape, so a registration the loader would reject cannot
/// pass here.
fn row() -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": "suite grade late",
        "kind": "policy",
        "scope": "tree",
        "lines": [CONFIG, FLAGGED],
        "module": "policy/nextest-slow.rego",
        "severity": "deny",
    }))
    .expect("the loader accepts the committed row's shape")
}

fn scan(root: &Path) -> rules::Scan {
    let verdicts = common::verdicts_in(root);
    // NO PATTERN ROWS, and that is a statement rather than an omission: this
    // module resolves none — the period is read with string builtins precisely so
    // no inline regex and no registry row is needed — so supplying any would be
    // input no consumer supplies and the cases would pass for the wrong reason.
    rules::run_static(
        &batten::loader::config::ParseCache::off(),
        &[row()],
        &[],
        batten::policy::Vocabulary {
            patterns: &[],
            verdicts: &verdicts,
            words: None,
            recorders: &[],
            registers: &[],
            traversals: &[],
            records: &[],
        },
        root,
    )
    .expect("the read surface runs a policy row")
}

fn rules_fired(root: &Path) -> Vec<String> {
    scan(root)
        .findings
        .into_iter()
        .map(|finding| finding.rule)
        .collect()
}

/// THE FIDELITY CASE. The COMMITTED bytes of the file that actually bans slow
/// tests here, scanned by the engine in a fixture — the repo root itself cannot be
/// scanned with a one-rule subset, because `check_registry_is_exhausted` then
/// reports every class the other rules would have raised.
/// `#MUTANT declaration-unread` reddens exactly here.
#[test]
fn the_committed_config_declares_a_terminating_slow_timeout() {
    let committed = batten::fsio::stream::source_text(common::at_root(CONFIG))
        .expect("the committed runner config is where the row says it is");
    let root = repo("nextest-slow-committed", Some(&committed));
    assert!(
        rules_fired(&root).is_empty(),
        "the committed {CONFIG} must declare a slow-timeout with terminate-after, at or \
         under the module's ceiling; if this fails the slow-test ban has been disarmed"
    );
}

/// THE CASE THIS TIER EXISTS FOR, and the one a `with input as` case cannot
/// decide. `check read never` carried a could-not-look arm that never fired
/// because its row named a glob and a glob matching nothing leaves the rule
/// SKIPPED. This row names a literal path; that it therefore still acquires the
/// source and still refuses is measured here rather than assumed.
///
/// It is also the channel probe: a clean report and a module that never ran are
/// byte-identical, and this reddening is what tells them apart.
#[test]
fn an_absent_runner_config_is_refused() {
    let root = repo("nextest-slow-absent", None);
    assert_eq!(
        rules_fired(&root),
        vec![UNBOUNDED.to_owned()],
        "deleting the runner config removes the ban, and must refuse rather than read clean"
    );
}

/// `period` ALONE ONLY REPORTS. Without `terminate-after` nextest marks a case
/// slow and lets it run, so this is not a ban and must not read as one.
#[test]
fn a_declaration_without_terminate_after_is_refused() {
    let root = repo("nextest-slow-report-only", Some(REPORT_ONLY));
    assert_eq!(rules_fired(&root), vec![UNBOUNDED.to_owned()]);
    // A PERIOD WITH NO MULTIPLIER is just as unbounded: `kill_seconds` reads the
    // multiplier by splitting on `terminate-after`, so this line yields no kill.
    let root = repo(
        "nextest-slow-period-only",
        Some("[profile.default]\nslow-timeout = { period = \"10s\" }\n"),
    );
    assert_eq!(rules_fired(&root), vec![UNBOUNDED.to_owned()]);
}

/// THE RATCHET, over the engine. A period above the committed ceiling is refused.
#[test]
fn a_period_above_the_ceiling_is_refused() {
    let root = repo("nextest-slow-raised", Some(RAISED_BODY));
    assert_eq!(rules_fired(&root), vec![RAISED.to_owned()]);
}

/// THE HOLE THE FIRST VERSION OF THIS MODULE SHIPPED WITH, over the engine.
///
/// That version bounded `period` alone. `period` is only when a case is MARKED
/// slow; `terminate-after` is the multiplier that decides when it is actually
/// killed, so a small period with a large multiplier passed the gate while
/// banning nothing — 10ms x 2000 is a 20s kill behind a period at the flag
/// ceiling. The bound has to be on the product, because the product is what
/// refuses a test.
#[test]
fn a_small_period_with_a_large_multiplier_is_refused() {
    let root = repo(
        "nextest-slow-large-multiplier",
        Some("[profile.default]\nslow-timeout = { period = \"10ms\", terminate-after = 2000 }\n"),
    );
    assert_eq!(
        rules_fired(&root),
        vec![RAISED.to_owned()],
        "the kill threshold is period x terminate-after; a gate reading the period alone \
         passes this and bans nothing"
    );
}

/// AND LOWERING IS FREE — the asymmetry that makes this a ratchet rather than an
/// equality check. Without this case the rule above is satisfied by a module that
/// refuses every value that is not exactly the ceiling, which would make every
/// speed-up negotiate with the gate.
#[test]
fn a_period_below_the_ceiling_is_clean() {
    let root = repo(
        "nextest-slow-lowered",
        Some("[profile.default]\nslow-timeout = { period = \"4ms\", terminate-after = 9 }\n"),
    );
    assert!(rules_fired(&root).is_empty());
}

/// THE FLAG HAS ITS OWN CEILING. A 20ms period kills at 2s, inside the kill
/// ceiling, and flags fewer cases: the ratchet loosened with no case faster.
#[test]
fn a_flag_period_above_10ms_is_refused() {
    let root = repo(
        "nextest-slow-flag-raised",
        Some("[profile.default]\nslow-timeout = { period = \"20ms\", terminate-after = 100 }\n"),
    );
    assert_eq!(rules_fired(&root), vec![RAISED.to_owned()]);
}

/// THE RATCHET'S ANCHOR. `batten record suites` passes any count where no count
/// is committed, so a tree without one has disarmed the ratchet on the flag.
#[test]
fn an_absent_flag_count_is_refused() {
    let root = repo_without_count("nextest-slow-no-count", Some(ARMED));
    assert_eq!(rules_fired(&root), vec![UNBOUNDED.to_owned()]);
}

/// A UNIT THE MODULE CANNOT CONVERT REFUSES rather than leaving the comparison
/// unreachable. `2m` is a legal nextest value, and without this arm it would read
/// as a clean tree while no bound was being enforced at all — the silent hole the
/// module's header calls fail-closed.
#[test]
fn a_period_in_an_unconvertible_unit_is_refused() {
    let root = repo(
        "nextest-slow-minutes",
        Some("[profile.default]\nslow-timeout = { period = \"2m\", terminate-after = 3 }\n"),
    );
    assert_eq!(rules_fired(&root), vec![UNBOUNDED.to_owned()]);
}

/// AND A COMMENTED-OUT DECLARATION IS NOT ONE. The ordinary shape of "this was
/// flaky, disabling it for now" leaves the text in the file, which is exactly how
/// `check read never`'s first draft was defeated by its own documentation.
#[test]
fn a_commented_declaration_does_not_arm_the_ban() {
    let root = repo(
        "nextest-slow-commented",
        Some("[profile.default]\n# slow-timeout = { period = \"10s\", terminate-after = 9 }\n"),
    );
    assert_eq!(rules_fired(&root), vec![UNBOUNDED.to_owned()]);
}

/// FLAKES ARE FIXED, NEVER RETRIED (CLOUD-2059), over the engine. A retry turns a
/// case that fails one run in three into a green suite.
#[test]
fn a_retry_declaration_is_refused() {
    let root = repo(
        "nextest-slow-retries",
        Some(&format!("{ARMED}retries = 2\n")),
    );
    assert_eq!(rules_fired(&root), vec![RETRIED.to_owned()]);
}

/// A SCHEDULING EXCEPTION NOBODY EXPLAINED: the override this repository carried
/// until CLOUD-2059 had exactly this shape and no comment of its own.
#[test]
fn an_override_citing_no_row_is_refused() {
    let root = repo(
        "nextest-slow-unfiled",
        Some(&format!("{ARMED}{UNFILED_THREADS}")),
    );
    assert_eq!(rules_fired(&root), vec![UNFILED.to_owned()]);
}

/// AN OVERRIDE THAT LIFTS THE KILL, citing nothing. A `slow-timeout` with a
/// period and no `terminate-after` kills nothing, so for the tests it selects it
/// is the ban switched off — the least bounded exception there is. Read through a
/// `terminate-after` conjunct it was no override at all and owed no reason
/// (#1276's sweep, where `terminator-unread` survived because no other case could
/// observe that conjunct).
#[test]
fn an_unterminated_override_citing_no_row_is_refused() {
    let root = repo(
        "nextest-slow-unterminated-override",
        Some(&format!(
            "{ARMED}\n[[profile.default.overrides]]\nfilter = 'test(heavy)'\n\
             slow-timeout = {{ period = \"60s\" }}\n"
        )),
    );
    assert_eq!(rules_fired(&root), vec![UNFILED.to_owned()]);
}

/// AND THE SAME OVERRIDE WITH A ROW DIRECTLY ABOVE IT IS CLEAN, which is what
/// shows the refusal turns on the missing reason rather than on the override.
#[test]
fn an_override_that_cites_a_row_is_clean() {
    let root = repo(
        "nextest-slow-filed",
        Some(&format!(
            "{ARMED}\n# CLOUD-1641: this case measures the whole machine.{UNFILED_THREADS}"
        )),
    );
    assert!(rules_fired(&root).is_empty());
}

/// A ROW CITED FOR ANOTHER SECTION DOES NOT FILE THIS ONE. The 30-line window the
/// module used to read let exactly this through.
#[test]
fn a_citation_in_an_earlier_section_does_not_file_an_override() {
    let root = repo(
        "nextest-slow-borrowed",
        Some(&format!(
            "# CLOUD-1641 owns the default bound.\n{ARMED}{UNFILED_THREADS}"
        )),
    );
    assert_eq!(rules_fired(&root), vec![UNFILED.to_owned()]);
}
