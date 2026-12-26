//! CLOUD-745's scope clause, held as a mechanism rather than as a promise.
//!
//! The row vendors an async runtime, and the whole of what makes that
//! affordable is that it reaches exactly one call site. That is a CLAIM the row
//! makes about the rest of the crate, so it is this row's to prove — the
//! acceptance says as much, and it says the other half too: *"a diff touching
//! those has outgrown this issue"*. So these cases assert **over the committed
//! files**, and none of them edits the module it is about.
//!
//! ## What is held elsewhere, and is deliberately not restated here
//!
//! Three of the four scope clauses already carry a live mechanism, and a second
//! reading of any of them would be a second authority that can drift:
//!
//! * *the hook path constructs no runtime* — `policy/module-layering.rego`
//!   forbids the edge `hook -> fetch` over the RESOLVED `use` graph, which is a
//!   `deny` in `batten check` rather than a text match;
//! * *never multi-thread, never `tokio::signal`* —
//!   `crates/batten/tests/it/spawn_census.rs` reads the `tokio` feature list out of
//!   the manifest, so both are compile errors rather than lint findings;
//! * *the lock is still an OS advisory lock* — `crates/batten/tests/it/bundle.rs` asserts the
//!   behaviour the choice was made for, that a `SIGKILL`ed writer leaves a
//!   reader a defined answer;
//! * *`tree_files` is byte-identical across runs* —
//!   `crates/batten/tests/it/walker.rs`.
//!
//! What was left with no sensor is the drain clause, and this file is that
//! sensor. It is a **text** assertion over `exec.rs`, which is the weakest of
//! the three instrument classes `rules/scanning.md` ranks — chosen
//! anyway, and the reason is worth writing down: the event it exists to catch is
//! somebody rewriting two OS threads as tasks, and that rewrite necessarily
//! introduces the tokens below. It cannot catch a subtler change, and no §7
//! claim here says otherwise.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use common::at_root;

/// The module the drain clause is about.
fn exec_source() -> String {
    batten::fsio::stream::source_text(at_root("crates/batten/src/exec.rs"))
        .expect("exec.rs is committed")
}

#[test]
fn the_pipe_drains_are_still_os_threads_rather_than_tasks() {
    // The clause: `exec.rs` still spawns its two drain threads. CLOUD-427's
    // process-group protocol interoperates with mise's supervisor, so rewriting
    // these as tasks changes a negotiated protocol rather than a call site —
    // which is why the row put it out of scope instead of merely not doing it.
    let source = exec_source();
    assert!(
        source.contains("std::thread::spawn"),
        "exec.rs must still spawn OS threads for its pipe drains"
    );
    assert!(
        source.contains("std::thread::scope"),
        "the `--jobs` wave is a scoped-thread wave, per rules/rust.md's table"
    );
}

#[test]
fn the_runtime_never_reaches_the_module_that_owns_a_process_group() {
    // Hardening item 6's precondition, and the reason the hard case does not
    // exist: `provision::apply` and `Forwarding::install` never coexist in one
    // process, so no signalled path has a runtime under it. A `tokio` token
    // appearing in this module is the event that would make that false — and it
    // would arrive quietly, because both halves compile.
    let source = exec_source();
    assert!(
        !source.contains("tokio"),
        "exec.rs must name no runtime: a fetch running while a process group is \
         managed needs a CancellationToken and a select!, which is a different \
         design from the one CLOUD-745 scoped"
    );
}

#[test]
fn the_network_callers_are_the_declared_ones_and_nothing_else() {
    // The claim the row asks nobody to over-read: the network call sites in the
    // crate are ENUMERATED. Everything else is local files, the deliberately
    // serial walk, or subprocess pipes. `fetch` is the adapter; a module naming
    // the client that is not on this list is the event here.
    //
    // **BOTH ENTRY POINTS ARE SCANNED, and adding the second one is half of what
    // CLOUD-1260 owed this gate.** `fetch::spend` is where the sequenced form
    // lives, and a scan that knew only `fetch::get(` would have let a second
    // network caller land while still reporting the sentence above. A gate that
    // cannot see the call it is about is the dead-gate class one layer out of
    // Rego.
    // EVERY CRATE'S ENGINE SOURCES (CLOUD-2789): `lease.rs` and `rest.rs` moved
    // into `batten-core` and `batten-base`, and a walk of `crates/batten/src`
    // alone stopped seeing two of the declared callers, which is a gate that
    // cannot see the calls it is about.
    //
    // A CALL NODE on the one lossless parse, not a substring: a doc comment
    // naming `fetch::get(` is a token, and so is a string holding it.
    //
    // THE SCAN OVER A SYNTHETIC SET, THE TREE IN `tree-gates` (CLOUD-2904): a
    // module calling each entry point is a caller; one naming the adapter only
    // in a comment or a string is not. The engine sources against the declared
    // list below are `callers_over_the_tree`'s.
    let get = ["fetch", "::get"].concat();
    let spend = ["fetch", "::spend"].concat();
    let sources = [
        ("a.rs".to_owned(), format!("fn a() {{ {get}(u); }}\n")),
        (
            "b.rs".to_owned(),
            format!("fn b() {{ crate::{spend}(u, c); }}\n"),
        ),
        (
            "c.rs".to_owned(),
            format!("/// calls `{get}(`\nfn c() {{ let _ = \"{spend}(x)\"; }}\n"),
        ),
    ];
    assert_eq!(callers_in(&sources), ["a.rs", "b.rs"]);
}

/// The file names among `sources` (`(file name, text)`) that call the network
/// adapter, sorted.
fn callers_in(sources: &[(String, String)]) -> Vec<String> {
    use ra_ap_syntax::{AstNode as _, ast};
    let mut callers: Vec<String> = Vec::new();
    for (name, source) in sources {
        let batten_facts::facts::Look::Is(file) =
            batten_facts::source::rust_tree(source, ra_ap_syntax::Edition::Edition2024)
        else {
            panic!("{name} did not parse: an unread file is could-not-look, never no caller");
        };
        let calls_adapter = file
            .syntax()
            .descendants()
            .filter_map(ast::CallExpr::cast)
            .filter_map(|call| call.expr())
            .any(|callee| {
                let text = callee.syntax().text().to_string();
                text.ends_with("fetch::get") || text.ends_with("fetch::spend")
            });
        if calls_adapter {
            callers.push(name.clone());
        }
    }
    callers.sort();
    callers
}

#[test]
#[ignore = "the whole-tree half of this file, run by the `tree-gates` step"]
fn callers_over_the_tree() {
    let sources: Vec<(String, String)> = common::engine_sources()
        .into_iter()
        .map(|path| {
            let source = batten::fsio::stream::source_text(&path).expect("a tracked engine source");
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned();
            (name, source)
        })
        .collect();
    assert_eq!(
        callers_in(&sources),
        // `lease.rs` is the third and it is the one that had to be argued rather
        // than noticed (CLOUD-1274). It speaks git's smart-HTTP protocol —
        // `GET /info/refs`, `POST /git-receive-pack`, `POST /git-upload-pack` —
        // over this adapter, because every OTHER way to reach a git remote from
        // this crate is refused by a gate that cannot be edited: gix's own
        // transports resolve `reqwest` plus two `FRAMEWORK_CRATES` names, and
        // every `git2` configuration that can reach HTTPS resolves `openssl-sys`,
        // which `macos-link-check` rule 2 refuses BY NAME. `Cargo.toml`'s
        // `gix-packetline` block is the measurement behind that sentence.
        //
        // So the adapter stays the one door and the list stays closed. What
        // keeps `lease.rs` off the gate paths is not this row but
        // `policy/module-layering.rego`, where `hook -> lease` and
        // `check -> lease` are forbidden over the resolved use graph.
        //
        // `rest.rs` is the fourth (CLOUD-1338), and it arrived by REMOVING call
        // sites rather than adding one. Four modules were reaching the forge's
        // REST tier by spawning its client, each with an
        // `#[expect(clippy::disallowed_types)]` whose reason said this crate
        // carries no HTTP client that resolves a forge credential — which was
        // false, and `lease.rs` two entries up was already disproving it. Those
        // four now read one door here, so the count of modules touching the
        // network went from seven to four and this list grew by one.
        //
        // It is a MODULE rather than four call sites for the reason `lease.rs`
        // is one: the credential belongs to whoever builds the request, and a
        // token resolved in four places is four places it can be printed.
        //
        // `unsubscribe.rs` is the fifth (CLOUD-843, retiring `pr-unsubscribed.sh`),
        // and it is not `mcp.rs`'s door wearing another name. `mcp.rs` builds a
        // request from a declared `[mcp]` source and the credential that source
        // names; this is the HOST's own session channel — the endpoint, tool and
        // token file the `[hook]` host table declares for this harness — which no
        // `[mcp]` row describes. It resolves that token in one place, as the other
        // four do, and the retired body spent it through `curl` instead.
        //
        // `engine.rs` is the sixth (CLOUD-2062): a pinned release's binary and its
        // `SHA256SUMS` are fetched from the engine's own repository, anonymously,
        // and installed only when the digest agrees. No credential is resolved, and
        // `lib.rs` stays off this list — the update CALLS the module, it does not
        // open the door itself.
        vec![
            "engine.rs".to_owned(),
            "lease.rs".to_owned(),
            "mcp.rs".to_owned(),
            "provision.rs".to_owned(),
            "rest.rs".to_owned(),
            "unsubscribe.rs".to_owned(),
        ],
        "exactly these modules may call the network adapter"
    );
}
