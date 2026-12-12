//! gix stays in the git modules (CLOUD-718, widened by CLOUD-1274), over a
//! fixture workspace. The same check over this repository is the `tree-gates`
//! step (CLOUD-3129 H12); it moved here from `batten-core`'s `git::tests`,
//! where it read every workspace source on each run.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use crate::tree_checks as checks;

/// Fails by: a module outside `git.rs`, `gitwrite.rs` and `lease.rs` naming
/// `gix::` passing, or a `git.rs` in ANOTHER crate passing by its file name.
#[test]
fn gix_is_confined_to_the_git_modules() {
    let crates = common::scratch("gix-confined");
    for (path, body) in [
        ("core/Cargo.toml", ""),
        ("core/src/git.rs", "fn f() { let _ = gix::open(\".\"); }\n"),
        ("core/src/gitwrite.rs", "fn f() { gix::init(\".\"); }\n"),
        ("core/src/lease.rs", "use gix::ObjectId;\n"),
        ("core/src/step.rs", "fn f() {}\n"),
        ("other/Cargo.toml", ""),
        ("other/src/lib.rs", "fn f() {}\n"),
    ] {
        common::write(&crates, path, body);
    }
    let home = crates.join("core/src");
    let sources = checks::workspace_sources(&crates, "src");
    assert_eq!(sources.len(), 5);
    assert_eq!(checks::gix_outside(&sources, &home), Vec::<String>::new());

    common::write(
        &crates,
        "core/src/step.rs",
        "fn f() { gix::open(\".\"); }\n",
    );
    common::write(&crates, "other/src/git.rs", "use gix::Repository;\n");
    let found = checks::gix_outside(&checks::workspace_sources(&crates, "src"), &home);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().any(|line| line.contains("core/src/step.rs")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|line| line.contains("other/src/git.rs")),
        "{found:?}"
    );

    // Anti-vacuity: every listed module exists and reaches gix.
    assert_eq!(checks::git_modules_vacuous(&home), Vec::<String>::new());
    common::write(&crates, "core/src/lease.rs", "fn f() {}\n");
    std::fs::remove_file(home.join("gitwrite.rs")).unwrap();
    let found = checks::git_modules_vacuous(&home);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("gitwrite.rs") && line.contains("does not exist"))
    );
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("lease.rs") && line.contains("reaches gix nowhere"))
    );
}
