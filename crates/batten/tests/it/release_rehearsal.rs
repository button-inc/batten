//! THE RELEASE REHEARSAL (CLOUD-2515): the tree, one release ahead.
//!
//! The release PR changes what no feature PR does: release-plz moves the
//! workspace version through `Cargo.toml`, `Cargo.lock` and the changelog, and
//! its pin-move step (`release-plz.yml`, "Move the engine pin") moves
//! `batten.toml`'s `engine` line to `v<version>`. A rule whose verdict depends on
//! any of those is therefore evaluated, for the first time, on the release PR
//! itself, and a head that may touch nothing but the release paths
//! (`release_path::RELEASE_PATHS`) can fix nothing it finds. That is how
//! `ci-parity`'s freeze arm held v0.0.217 red by construction for nine days.
//!
//! This case makes that release PR's state an ordinary PR's question. It copies
//! the tracked tree, moves the manifest, the lock and the pin to the next patch
//! release through `release_state::bump` (the crate's writer for those moves),
//! and runs every row that could read them, so a rule only the release PR would
//! trip fails here first, on the change that introduced it.
//!
//! THE CHANGELOG IS NOT MOVED, and that is a fidelity choice. `bump` renames
//! the `## [X]` heading, where release-plz adds a `## [X+1]` section above it, so
//! writing `bump`'s changelog would rehearse a tree no release PR has. No row
//! names the changelog today; one that does owes this case a release-plz-shaped
//! changelog move first.
//!
//! # Which rows
//!
//! A `policy` row on the `tree` scope, with a `module`, no `base`, that names a
//! moved path literally among its `sources`, `documents` or `line_sources`. Each
//! exclusion is a property rather than an id:
//!
//! * a preset row has no `module`, and reads the binary's vendored text;
//! * a `base` row asks git history, which a scratch copy does not carry and the
//!   moves do not change.
//!
//! # Why `RunOverSelection`
//!
//! The selection is partial, so the registry-exhaustion check a full load makes
//! (every declared verdict raised by some loaded module) would refuse it before
//! any rule ran. `RunOverSelection` is the narrowed caller's entitlement.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use batten::config_model::RuleKind;
use batten::preset_catalog::RuleScope;
use batten::release_state::{self, Files};
use batten::rules;

use crate::common;

/// The release paths this case moves, as they appear in a row's declarations.
const MOVED: [&str; 3] = ["Cargo.toml", "Cargo.lock", "batten.toml"];

/// Every tracked file of the checkout at `root`, copied under `scratch`.
fn copy_tracked(root: &Path, scratch: &Path) {
    // From the index, unquoted: plain `ls-files` C-quotes a path with unusual
    // bytes, which would read as missing below and drop out unseen.
    for path in batten::git::tracked_paths(root).expect("the tracked set") {
        let to = scratch.join(&path);
        fs::create_dir_all(to.parent().expect("a tracked file has a parent")).expect("scratch dir");
        match fs::copy(root.join(&path), &to) {
            Ok(_) => {}
            // A tracked path deleted in the working tree is not part of the
            // tree a rule reads, so it is not part of the rehearsal either.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => panic!("copy {path} into the rehearsal: {error}"),
        }
    }
}

/// Move the copy's manifest, lock and pin to the next patch release, and return
/// the version.
fn move_to_next_release(scratch: &Path) -> String {
    let read = |path: &str| fs::read_to_string(scratch.join(path)).expect("a release path");
    let write = |path: &str, text: &str| {
        fs::write(scratch.join(path), text).expect("write a moved release path");
    };
    let manifest = read("Cargo.toml");
    let current = batten::release_path::version_of(&manifest).expect("a workspace version");
    // `main` pins the release it carries; a working tree pinned to a source
    // build (`install:local`) is put back to that before the move.
    let pinned = batten::config_model::Pin {
        release: Some(format!("v{current}")),
        source: None,
    };
    let files = Files {
        manifest,
        lock: read("Cargo.lock"),
        // THE COPY'S OWN CONFIG WITH ONLY ITS PIN MOVED, as a release head is
        // (CLOUD-2960): the step-key view drops `[[step]]`'s `group`, and a
        // rehearsed tree without groups hides every task tiers 1 and 2 run
        // from `ci-parity`, which then refused them as CI-only.
        config: batten::engine::rewrite(&read("batten.toml"), &pinned),
        // Read because `bump` requires its heading; never written (above).
        changelog: read("crates/batten/CHANGELOG.md"),
    };
    let packages = release_state::workspace_packages(&files.lock);
    let (next, moved) = release_state::bump(&files, &current, &packages)
        .unwrap_or_else(|why| panic!("the release paths move as a release moves them: {why}"));
    write("Cargo.toml", &moved.manifest);
    write("Cargo.lock", &moved.lock);
    write("batten.toml", &moved.config);
    next
}

/// The tree one release ahead, and the version it moved to: built ONCE PER
/// NEXTEST RUN (CLOUD-2904) and read by every slot, since every slot rehearses
/// the same tree and a row only reads it. Built in a directory of this
/// process's own and renamed into place, so a slot never reads a half-built
/// tree; a process that loses the rename reads the winner's.
fn rehearsed() -> (std::path::PathBuf, String) {
    let run =
        std::env::var("NEXTEST_RUN_ID").unwrap_or_else(|_| format!("pid-{}", std::process::id()));
    let shared = common::scratch_parent()
        .parent()
        .expect("the target directory")
        .join("release-rehearsal")
        .join(&run);
    // THE MOVED MANIFEST NAMES THE VERSION, and a published tree is whole:
    // it is only ever renamed into place.
    let next_of = |tree: &Path| {
        let manifest = fs::read_to_string(tree.join("Cargo.toml")).ok()?;
        batten::release_path::version_of(&manifest)
    };
    if let Some(next) = next_of(&shared) {
        return (shared, next);
    }
    let root = common::at_root(".")
        .canonicalize()
        .expect("this checkout is where the manifest says it is");
    let scratch = common::scratch_repo("release-rehearsal");
    copy_tracked(&root, &scratch);
    // COMMITTED, AS THE CHECKOUT'S TREE IS (CLOUD-2904): the scratch is a
    // repository of its own, so the copy is its HEAD and the release move below
    // is the working change a release head makes over it.
    common::git_in(&scratch, &["add", "-A"]);
    common::git_in(&scratch, &["commit", "-q", "-m", "the committed tree"]);
    let next = move_to_next_release(&scratch);
    fs::create_dir_all(shared.parent().expect("the runs' directory")).expect("the runs' directory");
    if fs::rename(&scratch, &shared).is_err() {
        // ANOTHER SLOT PUBLISHED FIRST: read its tree, which is this one.
        let _ = fs::remove_dir_all(&scratch);
    }
    assert_eq!(next_of(&shared).as_deref(), Some(next.as_str()));
    (shared, next)
}

/// The committed config, and the rows this case rehearses, in declaration
/// order.
fn selection() -> (
    batten::config_model::Config,
    Vec<batten::config_model::Rule>,
) {
    let config = batten::loader::config::load(&common::committed_config_file("release-rehearsal"))
        .expect("the committed config loads");
    let selected: Vec<batten::config_model::Rule> = config
        .rules()
        .iter()
        .filter(|rule| {
            rule.kind == RuleKind::Policy
                && rule.scope == RuleScope::Tree
                && rule.module.is_some()
                && rule.base.is_none()
                && rule
                    .sources
                    .iter()
                    .chain(&rule.documents)
                    .chain(&rule.line_sources)
                    .any(|source| MOVED.contains(&source.as_str()))
        })
        .cloned()
        .collect();
    (config, selected)
}

/// The selection carries the row that held v0.0.217, and every selected row
/// has a slot.
#[test]
fn the_selection_carries_the_row_that_held_the_release() {
    let (_, selected) = selection();
    assert!(
        selected.iter().any(|rule| rule.id == "job check other"),
        "the selection carries the row that held v0.0.217: {:?}",
        selected.iter().map(|rule| &rule.id).collect::<Vec<_>>()
    );
    crate::policy_rows::hold_slots(selected.len(), "rehearsed rows");
}

/// ONE CASE PER SELECTED ROW (CLOUD-2904): the whole selection in one process
/// ran past nextest's kill.
mod the_release_rules_are_clean_one_release_ahead {
    crate::policy_rows::per_row!(super::clean_one_release_ahead);
}

/// The selected row at `slot` refuses nothing on the tree one release ahead.
fn clean_one_release_ahead(slot: usize) {
    let (config, selected) = selection();
    let Some(row) = selected.into_iter().nth(slot) else {
        return;
    };
    let selected = [row];
    let (scratch, next) = rehearsed();
    let scan = rules::run_static_over(
        &selected,
        config.provisions(),
        batten::policy::Vocabulary::from(&config),
        &scratch,
        rules::RunOptions {
            half: None,
            keyed_bases: &[],
            checks: batten::policy::ModuleChecks::RunOverSelection,
            scope: &rules::Scope::Tree,
            surface: batten::facts::Surface::Check,
            now: None,
        },
    )
    .expect("the selected rows run over the rehearsed tree");
    let found: Vec<String> = scan
        .findings
        .iter()
        .map(|finding| format!("{} {}:{:?}", finding.rule, finding.path, finding.line))
        .collect();
    assert!(
        found.is_empty(),
        "at v{next}, the release PR this tree would cut is refused by a rule it may not \
         satisfy (a release head changes only the release paths): {found:?}"
    );
}

/// Restored by name (CLOUD-2904; removed by a7c5eb9a0, which split it into the
/// per-row module of the same name). The whole-selection half of the original:
/// the selection is the one that held the release, and every row has its case.
#[test]
fn the_release_rules_are_clean_one_release_ahead() {
    the_selection_carries_the_row_that_held_the_release();
}
