//! `crate reach unsafe` (CLOUD-2798): the record writer (`batten record derive
//! crate-reach`) driven over a fixture `cargo metadata` document on stdin, the
//! module's one process surface. The module's verdicts are its own `test_`
//! rules, which judge `#MUTANT unlisted-admitted` in process (CLOUD-3136); the
//! reading's unit case is
//! `record::tests::the_crate_reach_reading_lists_each_members_reached_members_sorted`.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// A `cargo metadata` document: `top` reaches `mid` directly and `low` through
/// it, and `ext` is no member. Packages and nodes are listed out of name order,
/// so a writer that echoed the document's order is not sorted.
const METADATA: &str = r#"{
  "packages": [
    {"id": "top 1.0.0", "name": "top", "dependencies": [{"name": "mid"}, {"name": "ext"}]},
    {"id": "low 1.0.0", "name": "low", "dependencies": []},
    {"id": "ext 1.0.0", "name": "ext", "dependencies": []},
    {"id": "mid 1.0.0", "name": "mid", "dependencies": [{"name": "low"}]}
  ],
  "resolve": {"nodes": [
    {"id": "top 1.0.0", "features": [], "deps": [{"pkg": "mid 1.0.0"}, {"pkg": "ext 1.0.0"}]},
    {"id": "low 1.0.0", "features": [], "deps": []},
    {"id": "ext 1.0.0", "features": [], "deps": []},
    {"id": "mid 1.0.0", "features": [], "deps": [{"pkg": "low 1.0.0"}]}
  ]},
  "workspace_members": ["top 1.0.0", "mid 1.0.0", "low 1.0.0"]
}"#;

/// THE WRITER, THROUGH THE VERB (CLOUD-2798 §7): over a fixture metadata
/// document, `record derive crate-reach` emits one `reach` line per member,
/// members and reached names sorted, and the same bytes on a second run.
/// Fails by: a member's own name in its reach, the external package listed, a
/// transitive member missed, or the lines in document order.
#[test]
fn the_record_writer_emits_sorted_stable_reach_lines() {
    let dir = common::scratch("crate-reach-writer");
    common::write(&dir, "batten.toml", "version = 1\n");
    common::init_repo(&dir);
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-qm", "seed"]);
    let derive = || {
        let written = common::run_with_stdin(&dir, &["record", "derive", "crate-reach"], METADATA);
        assert!(
            written.status.success(),
            "the writer reads its graph: {}",
            String::from_utf8_lossy(&written.stderr)
        );
        String::from_utf8_lossy(&written.stdout).into_owned()
    };
    let first = derive();
    assert_eq!(first, "reach low\nreach mid low\nreach top low,mid\n");
    assert_eq!(derive(), first, "byte-stable across runs");
}
