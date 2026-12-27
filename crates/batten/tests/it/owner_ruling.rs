//! A row edit that removes or alters a recorded owner ruling is denied, and only
//! the owner admits it (CLOUD-2966).
//!
//! The `issue-read` mint records one digest per `> owner (asked <at>): ` marker
//! in the body it read (field 7); `row-rulings` compares those with the next
//! `save_issue`'s `description`, and `issue edit dropped` refuses a call that
//! keeps fewer, or that sends a `patch`. Every case drives the compiled hook
//! twice, as `todo_promotion.rs` does: the post-tool `get_issue` that mints, then
//! the pre-tool `save_issue` that decides. No receipt is written by hand.
//!
//! This is the module's `#MUTANT-SUITE`: `ruling-drop-unchecked` survives
//! everything but [`an_edit_that_drops_a_marker_is_denied`] and
//! [`an_edit_that_changes_a_byte_inside_one_is_denied`], and
//! `ruling-patch-unchecked` everything but
//! [`a_patch_to_a_row_with_a_marker_is_denied`].

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

use common::{Fixture, run, run_with_stdin, stderr, stdout};

const RULE: &str = "issue edit dropped";

/// The committed authority and every committed module, as `todo_promotion.rs`
/// stages them: a hand-written copy would pass over a config that differs.
fn repo(name: &str) -> PathBuf {
    repo_over(name, false)
}

/// [`repo`] over the WHOLE committed authority and every committed module, for
/// the census case that shows no other committed row decides this call.
fn committed_repo(name: &str) -> PathBuf {
    repo_over(name, true)
}

/// The fixture, over this row's rows alone or, when `whole`, the whole authority.
fn repo_over(name: &str, whole: bool) -> PathBuf {
    // The committed authority's `[epoch] tracked` surface, which `override
    // request` digests, so the fixture carries a stub of each path.
    //
    // ROWS-ONLY (CLOUD-2904): this row and `call answer unknown` (the quote
    // gate the recorded answers below satisfy), copied out of the committed
    // `batten.toml` by id, with the two modules they name. Every other committed
    // row and module is out of the fixture; that the whole config still lets
    // only this row decide is the census's.
    let rows = if whole {
        common::committed_config()
    } else {
        // The `issue-read` mint too, and the `[[pattern]]` table it grades
        // with: a case reads the row before it edits it, and the ruling is
        // judged against what that read minted.
        format!(
            "{}{}",
            common::committed_rows(&[
                ("rule", "id", RULE),
                ("rule", "id", "call answer unknown"),
                ("mint", "name", "issue-read"),
                // The class an override request names (`override request
                // --verdict`), declared by the authority's `[[verdict]]` row.
                ("verdict", "id", RULE),
            ]),
            common::declared_patterns()
        )
    };
    let mut staged = Fixture::new(name)
        .config(&rows)
        .file("AGENTS.md", "# fixture\n")
        .file("hk.pkl", "// fixture\n")
        .file("mise.lock", "")
        .file(".mcp.json", "{}\n")
        .file(".claude/settings.json", "{}\n");
    // The modules READ OFF THE ROWS, never named here: a consumer's policy
    // filename in `crates/**` is non-negotiable rule 1's (`source name other`).
    let parsed = batten::loader::config::parse(
        &batten::loader::config::ParseCache::off(),
        &rows,
        "batten.toml",
    )
    .expect("the rows parse");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for module in parsed
        .rules()
        .iter()
        .filter_map(|rule| rule.module.as_deref())
    {
        let source = batten::fsio::stream::source_text(root.join(module))
            .expect("the committed module is readable");
        staged = staged.file(module, &source);
    }
    let built = staged.git().base_commit().build();
    // The owner's answers the bodies quote, as the host's question hook records
    // them, so `call answer unknown` (CLOUD-2968) holds every quote and only
    // this row decides.
    recorded(&built, ANSWER);
    recorded(&built, &ANSWER.replace("nothing else", "nothing else."));
    built
}

/// The ruling's answer, two lines, as `asked::markers` reads it.
const ANSWER: &str = "a key covers what the unit reads\nand nothing else";

/// The ledger second the ruling cites.
const AT: u64 = 1_700_000_000;

/// Append the owner's `answer` at [`AT`] to `dir`'s asked ledger.
fn recorded(dir: &Path, answer: &str) {
    use std::io::Write as _;
    let entry = batten_facts::json::json!({
        "question": "Does a key cover what the unit reads?",
        "options": [{"label": "Yes", "description": "It does."}],
        "answer": answer,
        "at": AT,
    });
    let ledger = dir.join(".batten/asked.jsonl");
    std::fs::create_dir_all(ledger.parent().expect("a parent")).expect("the ledger dir");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&ledger)
        .expect("the ledger opens");
    writeln!(file, "{entry}").expect("the ledger line");
}

/// A body holding one owner ruling, two lines long, amid other prose.
const RULED: &str = "## Why\n\nsome prose\n\n> owner (asked 1700000000): a key covers what the unit reads\n> and nothing else\n\n## Mechanism\n\nmore prose\n";

/// A body with no marker at all.
const UNRULED: &str = "## Why\n\nsome prose\n";

/// Mint `issue-read.CLOUD-1` from a `get_issue` result carrying `description`.
fn read_the_row(repo: &Path, description: &str) {
    let envelope = batten_facts::json::json!({
        "hook_event_name": "PostToolUse",
        "tool_name": "mcp__Linear__get_issue",
        "tool_input": {"id": "CLOUD-1"},
        "tool_response": {
            "id": "CLOUD-1",
            "updatedAt": "2026-12-02T00:00:00.000Z",
            "description": description,
            "status": "In Progress",
        },
    });
    // A post-tool event carries no verdict, so its status is not asserted.
    let _ = common::adjudicate_output(repo, &["--harness", "exit-code"], &envelope.to_string());
}

/// Decide one `save_issue` with `arguments`: the exit code and all it said.
fn edit(repo: &Path, arguments: &batten_facts::json::Value) -> (Option<i32>, String) {
    let envelope = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "mcp__Linear__save_issue",
        "tool_input": arguments,
        // The asked ledger is found from the call's working directory.
        "cwd": repo,
    });
    let output =
        common::adjudicate_output(repo, &["--harness", "exit-code"], &envelope.to_string());
    (
        output.status.code(),
        format!("{}{}", stdout(&output), stderr(&output)),
    )
}

fn with_description(description: &str) -> batten_facts::json::Value {
    batten_facts::json::json!({ "id": "CLOUD-1", "description": description })
}

/// Fails by: the drop conjunct removed (`ruling-drop-unchecked`), or a fact that
/// counts the call's markers rather than intersecting them with the receipt's.
#[test]
fn an_edit_that_drops_a_marker_is_denied() {
    let repo = repo("owner-ruling-drop");
    read_the_row(&repo, RULED);
    let (code, said) = edit(&repo, &with_description(UNRULED));
    assert_eq!(code, Some(2), "dropping the ruling is refused: {said}");
    assert!(said.contains(RULE), "by this row: {said}");
    assert!(
        said.contains("CLOUD-1:1"),
        "naming the row and one dropped: {said}"
    );
    assert!(
        !said.contains("a key covers"),
        "and carrying no byte of the body: {said}"
    );
}

/// THE WHOLE-CONFIG HALF (CLOUD-2904): over the committed authority and every
/// module, dropping the ruling is still refused, and by this row — what the
/// rows-only [`repo`] cannot show, since only another committed row could
/// decide the call first or admit it. Ignored in the suite and run by the
/// `shape-census` step, because a whole-config load cannot meet the trophy.
#[test]
#[ignore = "whole-config census: the `shape-census` step runs it at verify (CLOUD-2904)"]
fn owner_ruling_census_the_committed_config_refuses_a_dropped_ruling() {
    let repo = committed_repo("owner-ruling-census");
    read_the_row(&repo, RULED);
    let (code, said) = edit(&repo, &with_description(UNRULED));
    assert_eq!(code, Some(2), "dropping the ruling is refused: {said}");
    assert!(said.contains(RULE), "by this row: {said}");
}

/// Fails by: a digest over the `at` alone, or over the first line alone, either
/// of which reads a changed continuation line as the same ruling.
#[test]
fn an_edit_that_changes_a_byte_inside_one_is_denied() {
    let repo = repo("owner-ruling-byte");
    read_the_row(&repo, RULED);
    let altered = RULED.replace("and nothing else", "and nothing else.");
    let (code, said) = edit(&repo, &with_description(&altered));
    assert_eq!(
        code,
        Some(2),
        "one changed byte is a changed ruling: {said}"
    );
    assert!(said.contains("CLOUD-1:1"), "{said}");
}

/// Fails by: the patch conjunct removed (`ruling-patch-unchecked`).
#[test]
fn a_patch_to_a_row_with_a_marker_is_denied() {
    let repo = repo("owner-ruling-patch");
    read_the_row(&repo, RULED);
    let (code, said) = edit(
        &repo,
        &batten_facts::json::json!({
            "id": "CLOUD-1",
            "patch": [{"old_string": "more prose", "new_string": "other prose"}],
        }),
    );
    assert_eq!(
        code,
        Some(2),
        "a partial edit cannot be judged, so it is refused: {said}"
    );
    assert!(said.contains("CLOUD-1:patch"), "{said}");
}

/// Fails by: `issue edit dropped` missing from `admission::OWNER_ONLY`, so the
/// agent's own articulation spends the admission.
#[test]
fn the_denial_is_admitted_only_by_the_owners_answer() {
    let repo = repo("owner-ruling-admission");
    read_the_row(&repo, RULED);
    let dropped = with_description(UNRULED);
    assert_eq!(edit(&repo, &dropped).0, Some(2), "the premise");

    let subject = "CLOUD-1:1";
    let answers = "precondition=the owner reversed this ruling in conversation\n\
                   lost=the row keeps a ruling its owner withdrew\n\
                   rejected-route=keeping the marker keeps the withdrawn ruling\n";
    let issued = run_with_stdin(
        &repo,
        &[
            "override",
            "request",
            "--rule",
            RULE,
            "--verdict",
            RULE,
            "--subject",
            subject,
        ],
        answers,
    );
    assert!(issued.status.success(), "{}", stderr(&issued));
    let admission = stdout(&issued)
        .split_whitespace()
        .last()
        .unwrap_or_default()
        .to_owned();
    let spend = |repo: &Path| {
        run(
            repo,
            &[
                "override",
                "spend",
                "--admission",
                &admission,
                "--rule",
                RULE,
                "--verdict",
                RULE,
                "--subject",
                subject,
            ],
        )
        .status
        .success()
    };

    assert!(!spend(&repo), "the agent's own answers never spend it");
    assert_eq!(
        edit(&repo, &dropped).0,
        Some(2),
        "so the edit is still refused"
    );

    common::owner_admits(&repo, RULE, RULE, subject);
    assert!(spend(&repo), "the owner's recorded yes spends it");
    let (code, said) = edit(&repo, &dropped);
    assert_eq!(code, Some(0), "and the edit is admitted: {said}");
}

/// Fails by: a gate that refuses any edit to a row holding a ruling. Passes
/// before and after this row.
#[test]
fn an_edit_outside_every_marker_passes() {
    let repo = repo("owner-ruling-outside");
    read_the_row(&repo, RULED);
    let elsewhere = RULED.replace("more prose", "rewritten prose");
    let (code, said) = edit(&repo, &with_description(&elsewhere));
    assert_eq!(
        code,
        Some(0),
        "prose outside the marker is the author's: {said}"
    );
}

/// Fails by: a call with no `description` read as dropping every ruling.
/// Passes before and after this row.
#[test]
fn a_state_change_with_no_description_passes() {
    let repo = repo("owner-ruling-state");
    read_the_row(&repo, RULED);
    let (code, said) = edit(
        &repo,
        // A field no other row gates: a status move would meet the board's own.
        &batten_facts::json::json!({ "id": "CLOUD-1", "title": "A clearer title" }),
    );
    assert_eq!(
        code,
        Some(0),
        "an edit with no description replaces no body: {said}"
    );
}

/// Fails by: a fact raised over a `none` receipt. Passes before and after.
#[test]
fn a_row_with_no_marker_is_untouched() {
    let repo = repo("owner-ruling-none");
    read_the_row(&repo, UNRULED);
    let (code, said) = edit(&repo, &with_description("## Why\n\nrewritten\n"));
    assert_eq!(
        code,
        Some(0),
        "a row with no ruling is not this gate's: {said}"
    );
    assert!(!said.contains(RULE), "{said}");
}

/// Fails by: the `is_number` guard dropped (`ruling-kept-unguarded`). A `kept`
/// that is not a number reaches `recorded - kept`, a builtin type error the
/// interpreter answers could-not-look and the bytecode reads as nothing, so
/// the two evaluators split on one input (CLOUD-2789).
#[test]
fn an_uncounted_kept_raises_nothing_on_either_evaluator() {
    // THE COMMITTED MODULE, LOADED ALONE (CLOUD-2904): the row as the committed
    // config declares it, against `policy/owner-ruling.rego` in this checkout,
    // checked and compiled for both evaluators. Resolving the whole config and
    // compiling every other bundle to reach this one is what cost 5.5 s; whether
    // the whole repository's policy loads is `config-loads`' to say.
    common::scratch_state_root();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let row: batten::config_model::Rule =
        batten_facts::json::from_value(batten_facts::json::json!({
            "id": RULE,
            "kind": "policy",
            "scope": "mediated_call",
            "module": "policy/owner-ruling.rego",
            "severity": "deny",
        }))
        .expect("the row the committed config declares");
    let verdicts = common::verdicts(&[RULE]);
    let vocabulary = batten::policy::Vocabulary {
        patterns: &[],
        verdicts: &verdicts,
        words: None,
        recorders: &[],
        registers: &[],
        traversals: &[],
        records: &[],
    };
    let bundles = batten::policy::load(
        (
            &batten_ambient::host::HostEnv::default(),
            &std::sync::Arc::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
        ),
        &repo,
        &[row],
        vocabulary,
        // THE MODULE'S QUESTIONS, NOT THE TABLE'S: one row loaded alone is a
        // selection, and whether every declared class is raised is the
        // unnarrowed load's (`config-loads`).
        batten::policy::ModuleChecks::RunOverSelection,
        None,
    )
    .expect("the committed module loads");
    let bundle = bundles
        .iter()
        .find(|bundle| bundle.id() == RULE)
        .expect("the row loads");
    let input = r#"{"call":{"arguments":{"id":"CLOUD-1"},"event":"pre-tool","tool":"mcp__x__save_issue"},"facts":{"row-rulings":{"kept":null,"patch":false,"recorded":1}}}"#;
    let interpreted = bundle
        .as_interpreted()
        .expect("a checked load keeps its interpreter");
    assert_eq!(
        format!("{:?}", batten::policy::deny(&interpreted, input)),
        "Is([])",
        "an uncounted kept is no reading, on the interpreter"
    );
    assert_eq!(
        format!("{:?}", batten::policy::deny(bundle, input)),
        "Is([])",
        "and on the bytecode"
    );
}
