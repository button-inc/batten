//! `test name undefined`, over the engine that builds its input (CLOUD-472).
//!
//! # The seam, and why the module's own suite cannot reach it
//!
//! `policy/obligations-bound.rego`'s `test_` rules pin the predicate against a
//! fabricated document. The question that decides whether this gate is alive is
//! a different one: does the ENGINE put the recorded obligation column at
//! `input.tree.records`, and does it put the named file's lines at
//! `input.tree.lines` under a key the predicate spells the same way?
//!
//! Both have a specific way to fail silently. The column is the eighth field of
//! a record line, so an off-by-one reads a neighbouring column and finds no
//! `:` — which looks exactly like "this row declared no obligations". And
//! `input.tree.lines` is keyed by declared path, so an obligation naming a file
//! outside the row's `line_sources` resolves to nothing and the slug can never
//! be found, which reads exactly like "the case has no mutation". A `with input
//! as` case cannot distinguish either, because it fabricates the shape it wants.
//!
//! # AND THIS SUITE FABRICATED THE RECORD TOO, WHICH IS THE SAME DEFECT
//!
//! Every fixture below spelled the column `1,<file>:<slug>` — a comma the
//! recorder has never written. `recorder.rs` renders a counted column as
//! `<count><counted-with><joined>` and this one declares `counted-with = ":"`,
//! so the real line is `1:<file>:<slug>`. The module parsed it with a comma, so
//! every obligation resolved to the file `"1"`, and `test name undefined` fired on
//! EVERY row carrying one. Measured 2026-09-03, on CLOUD-1402's own obligation.
//!
//! Reaching the engine was not enough, because this suite still hand-wrote the
//! record instead of driving the writer — so both tiers agreed with each other
//! and neither agreed with `recorder.rs`. The header above was already correct
//! that the entry separator is a `:` and the fixtures still got the COUNT
//! separator wrong, which is what makes this worth stating rather than quietly
//! correcting: knowing the format is not the same as writing it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use batten::config_model::{Rule, RuleKind};
use batten::preset_catalog::RuleScope;
use batten::rules;

/// A fixture repository carrying a board record and, optionally, the case file
/// an obligation names.
fn repo(name: &str, record: &[&str], case: Option<(&str, &str)>) -> PathBuf {
    repo_closing(name, record, case, &["closes 1:CLOUD-1"])
}

/// The same fixture, with the branch's closing set spelled out. An obligation is
/// owed at LANDING, so every case above is written against a pull request that
/// says it closes the recorded row — and the cases that vary this are what show
/// the narrowing is real rather than an always-true conjunct.
fn repo_closing(
    name: &str,
    record: &[&str],
    case: Option<(&str, &str)>,
    closes: &[&str],
) -> PathBuf {
    let root = common::scratch(name);
    common::git_in(&root, &["init", "--quiet", "--initial-branch", "work"]);
    common::git_in(&root, &["config", "user.email", "t@example.com"]);
    common::git_in(&root, &["config", "user.name", "t"]);
    fs::write(root.join("seed.txt"), "seed\n").expect("seed");
    common::git_in(&root, &["add", "-A"]);
    common::git_in(&root, &["commit", "--quiet", "-m", "base"]);
    let base = common::git_in(&root, &["rev-parse", "HEAD"]);
    common::git_in(&root, &["update-ref", "refs/remotes/origin/main", &base]);

    if let Some((path, body)) = case {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).expect("case parent");
        fs::write(full, body).expect("write the case file");
    }

    install_module(&root);
    write_record(&root, "board-writes", record);
    if !closes.is_empty() {
        write_record(&root, "pr-closes", closes);
    }
    root
}

/// The fixture with several files written beside the record, as a declaring
/// file, the suite it names and the authority enrolling it are three files.
fn repo_with(name: &str, record: &[&str], files: &[(&str, &str)]) -> PathBuf {
    let root = repo(name, record, None);
    for (path, body) in files {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).expect("file parent");
        fs::write(full, body).expect("write the fixture file");
    }
    root
}

/// The authority enrolling `gates` in `[mutate]`, which is what makes a row in
/// their files one a sweep applies.
fn enrolling(gates: &str) -> String {
    format!("version = 1\n\n[mutate]\ngates = [{gates}]\n")
}

/// A declaring module naming its suite and carrying one row for `slug-one`.
const DECLARING: &str =
    "#MUTANT-SUITE crates/batten/tests/it/x.rs\n#MUTANT slug-one|s@a@b@|the_case\n";

/// The suite that holds the case `DECLARING` names.
const SUITE: (&str, &str) = ("crates/batten/tests/it/x.rs", "#[test]\nfn the_case() {}\n");

fn write_record(root: &Path, name: &str, lines: &[&str]) {
    let git_dir = common::git_in(root, &["rev-parse", "--absolute-git-dir"]);
    let path = batten::recorder::record_path(Path::new(git_dir.trim()), name, "work", None);
    fs::create_dir_all(path.parent().unwrap()).expect("receipts dir");
    fs::write(path, format!("{}\n", lines.join("\n"))).expect("write the record");
}

fn install_module(root: &Path) {
    let source = common::at_root("policy/obligations-bound.rego")
        .canonicalize()
        .expect("the committed module is where the row says it is");
    fs::create_dir_all(root.join("policy")).expect("scratch policy dir");
    fs::copy(source, root.join("policy/obligations-bound.rego")).expect("install committed module");
}

/// The committed row's shape, including `line_sources` — the field this suite
/// exists to keep honest, since a glob that misses the named file makes every
/// obligation unbindable for a reason no message would name.
///
/// READ from `batten.toml`, never copied (#1276): the copy pinned four globs
/// while the committed row had grown to eleven and still missed
/// `.config/nextest.toml`, `action.yml`, the workflows and
/// `hk-fix-selection.pkl`, and every case here passed over it.
fn row() -> Rule {
    common::committed_rule(UNBOUND)
}

/// THE POPULATION, over this repository: every tracked file declaring a row is
/// one the committed row reads, so an obligation naming any of them can bind.
#[test]
fn every_declaring_file_in_this_repository_is_read() {
    let unread = common::declaring_files_unread(&row());
    assert!(
        unread.is_empty(),
        "declaring files outside `{UNBOUND}`'s line_sources: {unread:?}"
    );
}

/// Two recorders, because the module reads two records: the board writes it
/// judges, and the closing set that says which of those rows this branch is
/// LANDING. Declaring only the first is not a smaller fixture but a different
/// one — the engine projects a record under `input.tree.records` only for a
/// recorder the config declares, so the closing set would resolve to nothing and
/// every refusal case would pass for the wrong reason. Measured here, in exactly
/// that shape, before this second row existed.
fn recorders() -> Vec<batten::config_model::RecorderDeclared> {
    vec![
        declared("board-writes", "save_issue", "issue"),
        declared("pr-closes", "pull_request_read", "closes"),
    ]
}

fn declared(name: &str, tool: &str, kind: &str) -> batten::config_model::RecorderDeclared {
    batten::config_model::RecorderDeclared {
        name: name.to_owned(),
        record: name.to_owned(),
        tool: tool.to_owned(),
        key: batten::config_model::RecordKey::Branch,
        requires: Vec::new(),
        refused_when_input: Vec::new(),
        refused_when_result: Vec::new(),
        requires_input_matching: std::collections::BTreeMap::new(),
        requires_recorded: None,
        columns: vec![batten::config_model::Column {
            name: "kind".to_owned(),
            value: batten::config_model::Value::Literal(kind.to_owned()),
            minus: None,
            without: None,
            counted_with: None,
            zero_is_a_count: false,
        }],
    }
}

fn verdicts(root: &Path) -> Vec<String> {
    let declared = recorders();
    let verdicts = common::verdicts_in(root);
    rules::run_static(
        &[row()],
        &[],
        batten::policy::Vocabulary {
            patterns: &[],
            verdicts: &verdicts,
            words: None,
            recorders: &declared,
            registers: &[],
            traversals: &[],
            records: &[],
        },
        root,
    )
    .expect("the read surface runs a policy row")
    .findings
    .into_iter()
    .map(|finding| finding.rule)
    .collect()
}

const UNBOUND: &str = "test name undefined";

/// The record line the recorder writes: eight fields, with the obligation set
/// last. Built here rather than inlined so an off-by-one in the module's column
/// index is a failure in every case at once rather than a silent pass in each.
fn line(obligations: &str) -> String {
    format!("issue CLOUD-1 2026-01-01T00:00:00Z ready - - - {obligations}")
}

// ---------------------------------------------------------------------------
// THE READ SEAM.
// ---------------------------------------------------------------------------

/// A bound obligation is clean, and this is the case that proves the ENGINE
/// reaches both inputs: the record's eighth column AND the named file's lines.
/// If either resolved to nothing, this would pass for the wrong reason — so the
/// refusal cases below are what give it meaning, and it is what gives them
/// theirs.
#[test]
fn a_bound_obligation_reaches_the_predicate_and_is_clean() {
    let root = repo_with(
        "obligations-bound-clean",
        &[&line("1:policy/subject.rego:slug-one")],
        &[
            ("policy/subject.rego", DECLARING),
            SUITE,
            ("batten.toml", &enrolling("\"subject\"")),
        ],
    );
    assert!(
        verdicts(&root).is_empty(),
        "an enrolled gate's row names a case its suite carries: {:?}",
        verdicts(&root)
    );
}

/// THE `//` OPENER binds as `#` does: `hk.pkl` declares its rows with it.
#[test]
fn a_slash_opened_row_in_an_enrolled_file_binds() {
    let slashed = DECLARING.replace('#', "/".repeat(2).as_str());
    let root = repo_with(
        "obligations-bound-slash",
        &[&line("1:hk.pkl:slug-one")],
        &[
            ("hk.pkl", &slashed),
            SUITE,
            ("batten.toml", &enrolling("\"hk.pkl\"")),
        ],
    );
    assert!(verdicts(&root).is_empty(), "{:?}", verdicts(&root));
}

/// THE SLUG IN PROSE IS NOT A ROW (#1276). The gate matched `MUTANT <slug>|`
/// anywhere in a line, so a comment mentioning the slug bound the obligation
/// to a mutation no sweep would ever apply.
#[test]
fn a_slug_mentioned_in_prose_is_unbound() {
    let root = repo_with(
        "obligations-prose",
        &[&line("1:policy/subject.rego:slug-one")],
        &[
            (
                "policy/subject.rego",
                "#MUTANT-SUITE crates/batten/tests/it/x.rs\n# see MUTANT slug-one|s@a@b@|the_case\n",
            ),
            SUITE,
            ("batten.toml", &enrolling("\"subject\"")),
        ],
    );
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

/// THE CASE IS CHECKED, by the marker gate's rule: the nearest suite above the
/// row, read for the case's last `::` segment. A row naming a case its suite
/// lacks is a mutation nothing can kill.
#[test]
fn a_row_whose_case_its_suite_lacks_is_unbound() {
    let root = repo_with(
        "obligations-case-missing",
        &[&line("1:policy/subject.rego:slug-one")],
        &[
            ("policy/subject.rego", DECLARING),
            (SUITE.0, "#[test]\nfn another_case() {}\n"),
            ("batten.toml", &enrolling("\"subject\"")),
        ],
    );
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

/// A ROW IN A FILE NO ENFORCED GATE OWNS is one no sweep applies, however well
/// it is written.
#[test]
fn a_row_in_a_file_no_gate_enrolls_is_unbound() {
    let root = repo_with(
        "obligations-unenrolled",
        &[&line("1:policy/subject.rego:slug-one")],
        &[
            ("policy/subject.rego", DECLARING),
            SUITE,
            ("batten.toml", &enrolling("\"other\"")),
        ],
    );
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

#[test]
fn an_obligation_naming_no_tracked_file_is_refused() {
    let root = repo(
        "obligations-no-file",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
    );
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

/// THE FILE EXISTS AND THE PROMISE IS STILL UNKEPT. A case with no mutation is a
/// case nothing has shown can fail, which is CLOUD-418's whole finding — and it
/// is a different remedy from a missing file, which is why the module carries
/// two arms rather than one.
#[test]
fn an_obligation_whose_slug_no_row_declares_is_refused() {
    let root = repo(
        "obligations-no-slug",
        &[&line("1:crates/batten/tests/it/x.rs:slug-one")],
        Some((
            "crates/batten/tests/it/x.rs",
            "#MUTANT other-slug|s@a@b@|the_case\n",
        )),
    );
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

/// The manifest line declaring which runner owns which sources, in `mise.toml`'s
/// own spelling (an inline `env` table).
const RUNNERS: &str =
    "[tasks.\"mutant:changed\"]\nenv = { MUTANT_RUNNERS = \"cargo-mutants=crates/**/*.rs\" }\n";

/// AN OBLIGATION ON A RUNNER-OWNED FILE NAMES THE RUNNER (CLOUD-2255). The
/// `mutation` of a Ready block whose test lives in a file `cargo-mutants` owns is
/// `cargo-mutants`, so no hand-written `#MUTANT` row is demanded there.
#[test]
fn a_runner_token_resolves_for_a_file_the_runner_owns() {
    let root = repo(
        "obligations-runner-owned",
        &[&line("1:crates/batten/src/x.rs:cargo-mutants")],
        Some(("crates/batten/src/x.rs", "pub fn x() {}\n")),
    );
    fs::write(root.join("mise.toml"), RUNNERS).expect("write the manifest");
    assert!(
        verdicts(&root).is_empty(),
        "the runner that owns the file answers the obligation: {:?}",
        verdicts(&root)
    );
}

/// THE SAME TOKEN ON A FILE THE RUNNER DOES NOT OWN IS UNBOUND: a bats suite is
/// no runner's, so its obligation still needs a `#MUTANT` row.
#[test]
fn a_runner_token_on_a_file_it_does_not_own_is_refused() {
    let root = repo(
        "obligations-runner-unowned",
        &[&line("1:tests/x.bats:cargo-mutants")],
        Some(("tests/x.bats", "@test \"x\" { true; }\n")),
    );
    fs::write(root.join("mise.toml"), RUNNERS).expect("write the manifest");
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

/// COULD-NOT-LOOK PASSES. A prose-dialect Ready block emits no obligations line,
/// so the column records `-`, and reading that as "declares none" would exempt
/// exactly the rows this gate exists for.
#[test]
fn a_row_with_no_obligations_column_is_not_judged() {
    let root = repo("obligations-absent", &[&line("-")], None);
    assert!(
        verdicts(&root).is_empty(),
        "`-` is could-not-look: {:?}",
        verdicts(&root)
    );
}

/// A MEASURED ZERO IS AN ANSWER. The object was read and declares no
/// obligations, which is a legitimate Ready block and must not be refused.
#[test]
fn a_row_declaring_no_obligations_passes() {
    let root = repo("obligations-zero", &[&line("0")], None);
    assert!(verdicts(&root).is_empty(), "{:?}", verdicts(&root));
}

/// THE RECORD IS A HISTORY AND THE GATE DECIDES OVER THE PRESENT. A row readied
/// and then un-readied carries both lines, and judging the superseded one makes
/// a corrected Ready block unfixable: the only remedies left are editing an
/// uncommittable receipt or writing a test for work that does not exist.
/// Measured on CLOUD-1336 (2026-09-02), filed with a claims object, un-refined
/// minutes later, and still refused.
///
/// Over the ENGINE rather than a fabricated document, because the ordering this
/// reads is the recorder's own append order and the stamp is the column it
/// writes — a `with input as` case would assert the reading against a record
/// this crate wrote by hand.
#[test]
fn a_superseded_obligation_is_not_judged() {
    let root = repo(
        "obligations-superseded",
        &[
            &line("1:crates/batten/tests/it/missing.rs:slug-one"),
            "issue CLOUD-1 2026-01-02T00:00:00Z unready - - - -",
        ],
        None,
    );
    assert!(
        verdicts(&root).is_empty(),
        "the later line is what the tracker now says: {:?}",
        verdicts(&root)
    );
}

/// ANTI-VACUITY for the case above: it is the LATEST line that decides, not the
/// presence of an un-ready one anywhere in the record. Without this, a row could
/// be un-readied once and never judged again.
#[test]
fn a_later_ready_line_supersedes_an_earlier_unready_one() {
    let root = repo(
        "obligations-re-readied",
        &[
            "issue CLOUD-1 2026-01-01T00:00:00Z unready - - - -",
            "issue CLOUD-1 2026-01-02T00:00:00Z ready - - - \
             1:crates/batten/tests/it/missing.rs:slug-one",
        ],
        None,
    );
    assert_eq!(verdicts(&root), vec![UNBOUND.to_owned()]);
}

/// THE OBLIGATION IS OWED AT LANDING. A row this branch recorded but is not
/// closing is a forward reference: `ready.rs` requires `tests` in every claims
/// object and says in as many words that "at refinement time the case does not
/// exist yet", so demanding it resolve on the branch that merely FILED the row
/// makes a refined row unlandable. Measured on CLOUD-1336 (2026-09-02).
#[test]
fn an_obligation_from_a_row_the_pr_does_not_close_is_not_judged() {
    let root = repo_closing(
        "obligations-not-closing",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
        &["closes 1:CLOUD-9"],
    );
    assert!(
        verdicts(&root).is_empty(),
        "the branch is not landing CLOUD-1: {:?}",
        verdicts(&root)
    );
}

/// ONLY THE NEWEST BODY FETCH CLOSES (CLOUD-2282). The recorder appends a line
/// per fetch, and a key only an older body named is a row this PR no longer
/// lands: on #1132, CLOUD-2258 was dropped from the body and still refused.
#[test]
fn a_key_dropped_from_the_latest_body_is_not_judged() {
    let root = repo_closing(
        "obligations-dropped-from-body",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
        &["closes 1:CLOUD-1", "closes 1:CLOUD-9"],
    );
    assert!(
        verdicts(&root).is_empty(),
        "the latest body no longer closes CLOUD-1: {:?}",
        verdicts(&root)
    );
}

/// ANTI-VACUITY: the same two fetches in the other order leave CLOUD-1 in the
/// newest body, so its unbound obligation is refused.
#[test]
fn a_key_in_the_latest_body_is_judged() {
    let root = repo_closing(
        "obligations-kept-in-body",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
        &["closes 1:CLOUD-9", "closes 1:CLOUD-1"],
    );
    assert!(
        !verdicts(&root).is_empty(),
        "the latest body closes CLOUD-1, so its obligation is judged"
    );
}

/// A NEWEST `closes -` IS COULD-NOT-LOOK (review of #1194): a fetch whose key
/// reader could not run says nothing about the body, so the earlier reading
/// still decides, and a transient failure never opens the gate.
#[test]
fn a_newest_unread_fetch_keeps_the_earlier_reading() {
    let root = repo_closing(
        "obligations-unread-newest",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
        &["closes 1:CLOUD-1", "closes -"],
    );
    assert!(
        !verdicts(&root).is_empty(),
        "the measured body still closes CLOUD-1, so its obligation is judged"
    );
}

/// A NEWEST `closes 0` IS A MEASURED NOTHING: the body as it stands closes no
/// row, so none is judged whatever an older body said.
#[test]
fn a_latest_body_closing_nothing_judges_no_row() {
    let root = repo_closing(
        "obligations-closes-nothing",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
        &["closes 1:CLOUD-1", "closes 0"],
    );
    assert!(verdicts(&root).is_empty(), "{:?}", verdicts(&root));
}

/// A MEASURED NOTHING CARRIES NO KEY (CLOUD-2444): without the `:` guard,
/// `closes 0` reads as the key `0`, so a row whose id is literally `0` would be
/// judged as landing. Not judged is the only reading of "the body closes nothing".
#[test]
fn a_measured_nothing_closes_no_row_named_zero() {
    let root = repo_closing(
        "obligations-nothing-is-not-zero",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one").replace("CLOUD-1", "0")],
        None,
        &["closes 0"],
    );
    assert!(verdicts(&root).is_empty(), "{:?}", verdicts(&root));

    // ANTI-VACUITY: a body that really closes `0` lands it, so it is judged.
    let closing = repo_closing(
        "obligations-zero-really-closed",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one").replace("CLOUD-1", "0")],
        None,
        &["closes 1:0"],
    );
    assert!(
        !verdicts(&closing).is_empty(),
        "a row the body closes is judged"
    );
}

/// AND AN ABSENT `pr-closes` RECORD JUDGES NOTHING. The same reading, reached the
/// other way: no pull request yet, or a key reader that could not run, is
/// could-not-look about whether the row is landing — and this module is already
/// silent wherever the board record itself is absent, so nothing is given up.
#[test]
fn an_absent_closes_record_judges_nothing() {
    let root = repo_closing(
        "obligations-no-closes-record",
        &[&line("1:crates/batten/tests/it/missing.rs:slug-one")],
        None,
        &[],
    );
    assert!(verdicts(&root).is_empty(), "{:?}", verdicts(&root));
}

/// ANTI-VACUITY over the whole file: the row this suite exercises is the one the
/// committed config declares, so a rename or a scope change reddens here rather
/// than leaving every case above passing over a module nothing runs.
#[test]
fn the_committed_row_is_the_one_these_cases_exercise() {
    let committed: Vec<Rule> =
        batten::loader::config::load(&common::committed_config_file("obligations-bound"))
            .expect("the committed config loads")
            .rules()
            .to_vec();
    let declared = committed
        .iter()
        .find(|rule| rule.id == "test name undefined")
        .expect("the committed config declares the row this suite exercises");
    assert_eq!(declared.kind, RuleKind::Policy);
    assert_eq!(declared.scope, RuleScope::Tree);
    // A glob that MATCHES a case file, not one whose text names the directory:
    // the row now reads every crate's tests as `crates/*/{tests,examples}/…`
    // (0c6a0c4c), which covers `crates/batten/tests` without spelling it.
    let case_file = "crates/batten/tests/it/obligations_bound.rs";
    assert!(
        declared.line_sources.iter().any(|glob| {
            globset::Glob::new(glob).is_ok_and(|glob| glob.compile_matcher().is_match(case_file))
        }),
        "an obligation naming a case file must be resolvable, or the slug can \
         never be found and the gate refuses for a reason no message names: {:?}",
        declared.line_sources
    );
}
