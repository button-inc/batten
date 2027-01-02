//! The compiled-binary tier for three repository modules (`rules/policy-modules.md`):
//! `policy/profile-read-first.rego` (`program measure first`),
//! `policy/profile-stripped.rego` (`program measure unread`) and
//! `policy/sed-line-address.rego` (`path edit unsafe`).
//!
//! Each module's inline Rego tests fabricate the input they decide over. This
//! suite drives the real hook with this repository's own committed config and
//! modules, so a key the engine never fills, or a row that never installs the
//! module, turns a case here red. Each module's `#MUTANT` row names the case
//! below that reddens when its deciding conjunct is removed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// This repository's own rows and modules, as committed: the same
/// `include_str!` contract `spawn_ceilings.rs` uses, so a hand-written copy of a
/// row cannot pass over a config that says something else.
///
/// IN-PROCESS SINCE CLOUD-2904: the committed config and modules are read
/// where they are committed, once per case process ([`common::decide`]), so
/// no copy is staged; `name` only labels the case.
fn repo(name: &str) -> &'static str {
    let _ = name;
    "committed"
}

/// What the hook said about one Bash `command`, stdout and stderr together.
fn said(repo: &str, command: &str) -> String {
    let _ = repo;
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": {"command": command},
    })
    .to_string();
    // PLACED IN THE CHECKOUT, as the binary run there was: `path edit unsafe`
    // judges only a call that reaches a repository. The decision and the
    // advisory channel together, as the binary's stdout and stderr were: a
    // `warn` row allows the call and speaks beside it.
    common::said_at(&payload, &common::at_root(".")).expect("the payload decodes")
}

/// `program measure first`: a profiler run by hand is sent to the skill, and a
/// program that is not a profiler is not.
#[test]
fn a_profiler_is_sent_to_the_skill() {
    let repo = repo("measure-first");
    let refused = said(repo, "mise exec -- hyperfine 'true'");
    assert!(refused.contains("program measure first"), "{refused}");
    let other = said(repo, "cargo --version");
    assert!(!other.contains("program measure first"), "{other}");
}

/// `program measure unread`: callgrind on the stripped release binary is
/// refused, and on a binary built with symbols it is not.
#[test]
fn callgrind_on_a_release_binary_is_refused() {
    let repo = repo("measure-unread");
    let refused = said(
        repo,
        "valgrind --tool=callgrind target/release/batten adjudicate",
    );
    assert!(refused.contains("program measure unread"), "{refused}");
    let symbols = said(
        repo,
        "valgrind --tool=callgrind target/profiling/batten adjudicate",
    );
    assert!(!symbols.contains("program measure unread"), "{symbols}");
}

/// `path edit unsafe`: an in-place `sed` aimed by line number is refused, and
/// the same edit aimed by pattern is not.
#[test]
fn a_line_addressed_in_place_edit_is_refused() {
    let repo = repo("edit-unsafe");
    let refused = said(repo, "sed -i 52s/a/b/ src/x.rs");
    assert!(refused.contains("path edit unsafe"), "{refused}");
    let pattern = said(repo, "sed -i /fn x/s/a/b/ src/x.rs");
    assert!(!pattern.contains("path edit unsafe"), "{pattern}");
}

#[test]
fn an_in_place_edit_under_an_unread_script_is_refused() {
    let repo = repo("edit-unread");
    let later = said(repo, "sed -i -e 's/a/b/;52d' src/x.rs");
    assert!(later.contains("path edit unsafe"), "{later}");
    let file = said(repo, "sed -i -f x.sed src/x.rs");
    assert!(file.contains("path edit unsafe"), "{file}");
}

/// A script that writes Rust source is advised against; one that only reads it, and
/// one that writes a non-Rust file, pass. Fails by: the write test dropped (a
/// read-only census refused), or the Rust test dropped (any write refused).
#[test]
fn a_script_writing_rust_source_is_refused() {
    let repo = repo("rewrite-loose");
    let writes = said(
        repo,
        "python3 -c \"p='src/x.rs';s=open(p).read();open(p,'w').write(s)\"",
    );
    assert!(writes.contains("path edit loose"), "{writes}");
    let reads = said(repo, "python3 -c \"print(open('src/x.rs').read())\"");
    assert!(!reads.contains("path edit loose"), "{reads}");
    let other = said(repo, "python3 -c \"open('notes.txt','w').write('x')\"");
    assert!(!other.contains("path edit loose"), "{other}");
}

/// `sed -i` and `perl -pi` over a `.rs` file are advised against; over a `.md` file
/// they are not. Fails by: the extension test dropped.
#[test]
fn an_in_place_stream_edit_of_rust_source_is_refused() {
    let repo = repo("stream-loose");
    let sed = said(repo, "sed -i s/a/b/ src/x.rs");
    assert!(sed.contains("path edit loose"), "{sed}");
    let perl = said(repo, "perl -pi -e s/a/b/ src/x.rs");
    assert!(perl.contains("path edit loose"), "{perl}");
    let prose = said(repo, "sed -i s/a/b/ README.md");
    assert!(!prose.contains("path edit loose"), "{prose}");
}
