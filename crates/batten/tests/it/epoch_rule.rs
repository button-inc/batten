//! The epoch an admission binds is its own rule's (CLOUD-2779).
//!
//! It used to be the whole config surface's, so any `batten.toml` edit unbound
//! every outstanding admission: on #1276 narrowing one `[[pattern]]` unbound
//! four, and the `filed-row-settled` handler then refused every edit. Each case
//! holds one side of the property: an edit to what does not decide the rule
//! leaves its epoch alone, and an edit to what does moves it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use crate::common::Fixture;

/// A mediated shape rule, the module rule's row and module, and one pattern.
const CONFIG: &str = r#"version = 1

[[rule]]
id = "shape-refuses"
kind = "shape"
scope = "mediated_call"
severity = "deny"
pattern = "never-matches-anything"
reason = "the fixture's shape row; it exists to be bound, never to fire"

[[rule]]
id = "module-refuses"
no_fix_reason = "class 3 (a call rewrite): the fixture's module row"
kind = "policy"
scope = "mediated_call"
module = "policy/fixture.rego"
severity = "deny"

[[pattern]]
id = "unrelated"
regex = 'one'
"#;

const MODULE: &str = "package fixture\n";

fn repo(name: &str, config: &str, module: &str) -> PathBuf {
    Fixture::at(
        crate::common::outside_tmp()
            .join("batten-epoch-rule")
            .join(name),
    )
    .config(config)
    .files(&[("policy/fixture.rego", module)])
    .build()
}

fn epoch(dir: &Path, rule: &str) -> String {
    batten::epoch::for_rule(
        &batten::loader::config::ParseCache::off(),
        dir,
        None,
        rule,
        rule,
    )
    .expect("the rule's epoch resolves")
}

/// Fails by: a row no part of `shape-refuses` reads moving its epoch, which is
/// the defect — a pattern edit unbinding an admission it cannot affect.
#[test]
fn an_unrelated_pattern_leaves_a_rules_epoch_unchanged() {
    let before = repo("unrelated-before", CONFIG, MODULE);
    let edited = CONFIG.replace("regex = 'one'", "regex = 'two'");
    let after = repo("unrelated-after", &edited, MODULE);
    assert_eq!(
        epoch(&before, "shape-refuses"),
        epoch(&after, "shape-refuses")
    );
    // ...while the whole surface's epoch, the one admissions used to bind, moves.
    assert_ne!(
        batten::epoch::compute(&batten::loader::config::ParseCache::off(), &before, None).unwrap(),
        batten::epoch::compute(&batten::loader::config::ParseCache::off(), &after, None).unwrap()
    );
    // A comment is no rule's either.
    let commented = repo("unrelated-comment", &format!("# a note\n{CONFIG}"), MODULE);
    assert_eq!(
        epoch(&before, "shape-refuses"),
        epoch(&commented, "shape-refuses")
    );
}

/// Fails by: an edit to the rule's own row leaving its admissions bound.
#[test]
fn a_rules_own_row_moves_its_epoch() {
    let before = repo("own-row-before", CONFIG, MODULE);
    let edited = CONFIG.replace(
        "pattern = \"never-matches-anything\"",
        "pattern = \"matches-something-else\"",
    );
    let after = repo("own-row-after", &edited, MODULE);
    assert_ne!(
        epoch(&before, "shape-refuses"),
        epoch(&after, "shape-refuses")
    );
    // The other rule's epoch does not move with it.
    assert_eq!(
        epoch(&before, "module-refuses"),
        epoch(&after, "module-refuses")
    );
}

/// Fails by: a module edit leaving the module rule's admissions bound, or a
/// pattern the module may read by id not counting for it.
#[test]
fn a_rules_own_module_moves_its_epoch() {
    let before = repo("module-before", CONFIG, MODULE);
    let after = repo("module-after", CONFIG, "package fixture\n\nx := 1\n");
    assert_ne!(
        epoch(&before, "module-refuses"),
        epoch(&after, "module-refuses")
    );
    assert_eq!(
        epoch(&before, "shape-refuses"),
        epoch(&after, "shape-refuses")
    );
    // A pattern the module READS counts for it.
    let reads = repo("module-reads-before", CONFIG, READS_UNRELATED);
    let pattern = CONFIG.replace("regex = 'one'", "regex = 'two'");
    let repatterned = repo("module-pattern", &pattern, READS_UNRELATED);
    assert_ne!(
        epoch(&reads, "module-refuses"),
        epoch(&repatterned, "module-refuses")
    );
}

/// A module that reads the `unrelated` pattern by its literal id.
const READS_UNRELATED: &str = "package fixture\n\nimport rego.v1\n\nhit if regex.match(data.batten.patterns[\"unrelated\"], \"one\")\n";

/// The #1276 shape over a MODULE rule (`issue file held` is one): editing a
/// `[[pattern]]` row the rule's module never reads leaves its admissions bound.
///
/// Fails by: the projection keeping every `[[pattern]]` row whenever the rule
/// has a module, so narrowing `admit-asked` (read only by `admit-ask.rego`)
/// unbound `filed-here.rego`'s held admissions.
#[test]
fn an_unrelated_pattern_leaves_a_module_rules_epoch_unchanged() {
    let config = format!("{CONFIG}\n[[pattern]]\nid = \"other\"\nregex = 'x'\n");
    let before = repo("module-unrelated-before", &config, READS_UNRELATED);
    let after = repo(
        "module-unrelated-after",
        &config.replace("regex = 'x'", "regex = 'y'"),
        READS_UNRELATED,
    );
    assert_eq!(
        epoch(&before, "module-refuses"),
        epoch(&after, "module-refuses"),
        "a pattern the module never reads must not unbind its admissions"
    );
    // ...and the one it reads still does, so the case is not an empty projection.
    let read = repo(
        "module-unrelated-read",
        &config.replace("regex = 'one'", "regex = 'two'"),
        READS_UNRELATED,
    );
    assert_ne!(
        epoch(&before, "module-refuses"),
        epoch(&read, "module-refuses")
    );
    // A module whose id is not a literal can read any row, so every row counts.
    let dynamic = "package fixture\n\nimport rego.v1\n\nhit(id) if regex.match(data.batten.patterns[id], \"one\")\n";
    let dyn_before = repo("module-dynamic-before", &config, dynamic);
    let dyn_after = repo(
        "module-dynamic-after",
        &config.replace("regex = 'x'", "regex = 'y'"),
        dynamic,
    );
    assert_ne!(
        epoch(&dyn_before, "module-refuses"),
        epoch(&dyn_after, "module-refuses"),
        "a computed id may name any row"
    );
}
