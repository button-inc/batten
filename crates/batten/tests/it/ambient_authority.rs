//! CLOUD-763's bounds, each as a check with an exit code rather than a stated
//! intention.
//!
//! The verdict this file encodes: the axis `scopes` pairs on is **ambient
//! authority**, never "consumer-authored". A `command` row is excluded from the
//! mediated call because the process it starts can read any file, spawn anything
//! and reach the network — not because a consumer wrote the line that starts it.
//! A pure evaluator over supplied facts is admitted, because its authority is
//! exactly what the boundary handed it and the fact set is enumerable.
//!
//! The verdict came with four bounds, and the issue is explicit that they are
//! the condition on it rather than a wish list. The cross-product pin and the
//! first bound live beside the classification in `rules.rs`; the three that
//! reach outside the type live here.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::PathBuf;

use batten::facts::{Format, Look, Node};
use common::{Fixture, at_root, rust_sources, stderr};

/// Crates that would put ambient authority in the shipped binary's closure.
///
/// `jsonschema` is CLOUD-647's own constraint, and it is in the tree — as a
/// **dev**-dependency, which is exactly the distinction this checks.
///
/// ## `hyper` and `tokio` left this list, and the bound did not weaken
///
/// This list was a PROXY. The property it protects is CLOUD-745 item 5 and
/// CLOUD-747 constraint 3 — *"`batten hook` must build no runtime"* — and a
/// manifest scan could stand in for it only while tokio resolved to nothing.
/// Both `clippy.toml` and `rules/rust.md` say so in terms: the runtime
/// bans are *"inert today, because tokio resolves to nothing, and both go live
/// the day an HTTP client arrives"*. CLOUD-745 is the row that brings that day,
/// deliberately, after measuring that every alternative fails a link gate.
///
/// So absence is replaced by REACHABILITY, which is the property all along and
/// is strictly harder to satisfy by accident:
///
/// * `policy/module-layering.rego` forbids the edge `hook -> fetch` over the
///   RESOLVED `use` graph (CLOUD-762's fact, not a line predicate), so the one
///   module that builds a runtime is unreachable from the adjudicator. That is a
///   live `deny` row in `batten check`, not a comment.
/// * The `tokio` entry takes `default-features = false` without
///   `rt-multi-thread` or `signal`, so `new_multi_thread` and `tokio::signal`
///   are **compile errors** rather than lint findings — stronger than the
///   `clippy.toml` rows that name them, which is why those rows now carry
///   `allow-invalid` with that reason recorded.
/// * `path measure wrong` holds the mediated path to CLOUD-689's ceiling, which is what
///   a runtime on that path would break and what a manifest scan never measured.
///
/// The other clients stay listed. Nothing in this tree may reach the network
/// through a second stack, and `fetch.rs` is the one adapter that reaches it at
/// all.
const AMBIENT_CRATES: &[&str] = &[
    // TOKIO AND ITS HTTP GLUE ARE BACK ON THE LIST (CLOUD-3135): the network
    // is compio's now, on the same runtime as files and children, so a tokio
    // runtime anywhere in the shipped closure is a second IO stack.
    "tokio",
    "hyper-util",
    "hyper-rustls",
    "tokio-rustls",
    "reqwest",
    "ureq",
    "curl",
    "isahc",
    "surf",
    "attohttpc",
    "async-std",
    "smol",
    "jsonschema",
];

/// The dependency tables that reach the shipped binary. `dev-dependencies` is
/// deliberately absent: a test may link what the binary must not.
const SHIPPED_TABLES: &[&str] = &[
    "dependencies",
    "target.cfg(unix).dependencies",
    "target.cfg(windows).dependencies",
];

#[test]
fn bound_two_no_ambient_crate_reaches_the_shipped_closure() {
    // CLOUD-647's constraint, computed rather than promised — and computed with
    // the document fact CLOUD-772 landed, so this gate is also the first
    // consumer of it outside its own suite.
    //
    // Fails by: moving `jsonschema` out of `[dev-dependencies]`, or adding a
    // SECOND HTTP stack beside the one `fetch.rs` adapts. The first stack is
    // vendored on purpose (CLOUD-745) and its bound is reachability rather than
    // absence — see the list above for what carries it now.
    let text = batten::fsio::stream::source_text(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
    )
    .expect("read the crate manifest");
    let Look::Is(manifest) = Format::Toml.read(&text) else {
        panic!("the crate manifest did not parse");
    };
    let mut offenders = Vec::new();
    for table in SHIPPED_TABLES {
        let Look::Is(Node::Map(declared)) = manifest.at(table) else {
            // A table this manifest does not carry is not a finding: the Windows
            // target block genuinely does not exist here.
            continue;
        };
        for name in declared.keys() {
            if AMBIENT_CRATES.contains(&name.as_str()) {
                // Pointer-only: the table and the crate name, never the row.
                offenders.push(format!("{table}.{name}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "an ambient-authority crate reached the shipped closure, so `batten hook` would build a \
         runtime it promises not to (CLOUD-763 bound 2, CLOUD-745 item 5):\n  {}",
        offenders.join("\n  ")
    );
}

#[test]
fn the_dev_only_exception_is_real_and_not_an_empty_allowance() {
    // The bound above passes trivially if nothing it names is in the tree at all,
    // and an allowance nobody exercises is one nobody notices going stale. This
    // asserts the interesting half is live: `jsonschema` IS vendored, and it is
    // vendored where the binary does not link it.
    let text = batten::fsio::stream::source_text(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
    )
    .expect("read the crate manifest");
    let Look::Is(manifest) = Format::Toml.read(&text) else {
        panic!("the crate manifest did not parse");
    };
    assert_eq!(
        manifest.at("dev-dependencies.jsonschema.workspace"),
        Look::Is(&Node::Bool(true)),
        "the dev-only exception this bound is written against is no longer live"
    );
}

#[test]
fn bound_three_an_allow_row_cannot_override_a_deny() {
    // Deny-only and monotone. A rule may contribute a denial; nothing in the
    // config surface may produce an allow that takes one back — which preserves
    // §8's raise-only invariant and removes the allow/deny contradiction class by
    // construction rather than by detection.
    //
    // `severity = "allow"` is a per-row OFF switch, not a cross-row override, and
    // this is the case that says so: two rows match the same file, one denies and
    // one allows, and the run still fails.
    //
    // Fails by: letting an `allow` row suppress another row's finding.
    let dir = Fixture::new("authority-monotone")
        .config(
            "version = 1\n\
             [[rule]]\n\
             id = \"denies\"\n\
             kind = \"forbid\"\n\
             glob = \"**/*.rs\"\n\
             pattern = \"TODO\"\n\
             severity = \"deny\"\n\
             [[rule]]\n\
             id = \"switched-off\"\n\
             kind = \"forbid\"\n\
             glob = \"**/*.rs\"\n\
             pattern = \"TODO\"\n\
             severity = \"allow\"\n",
        )
        .file("lib.rs", "TODO fix this\n")
        .build();
    let output = common::run(&dir, &["check"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "an allow row took back another row's denial: {}",
        stderr(&output)
    );
}

#[test]
fn the_monotonicity_case_discriminates_on_severity() {
    // The case above asserts an exit code, and an exit code is only evidence if
    // the fixture could have produced the other one. The same tree with BOTH rows
    // switched off exits 0 — so the `2` above is the denial surviving, not the
    // fixture failing for some unrelated reason.
    let dir = Fixture::new("authority-monotone-off")
        .config(
            "version = 1\n\
             [[rule]]\n\
             id = \"switched-off\"\n\
             kind = \"forbid\"\n\
             glob = \"**/*.rs\"\n\
             pattern = \"TODO\"\n\
             severity = \"allow\"\n",
        )
        .file("lib.rs", "TODO fix this\n")
        .build();
    let output = common::run(&dir, &["check"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn bound_four_the_policy_authority_is_a_protected_path() {
    // §8's out-of-band property: an agent must not be able to edit the rules that
    // judge it. The module registry the bound ultimately names does not exist
    // yet, so this asserts the half that does — this repository's own authority
    // is inside its own protected set, which is the shape any future registry
    // path has to join.
    //
    // Consumer-side by construction: WHICH paths are protected is this
    // repository's business and lives in its `batten.toml`, never in the crate
    // (non-negotiable rule 1).
    //
    // Fails by: dropping the authority from the protected set — the maximal
    // weakening, since it disarms every gate at once including this one.
    let text =
        batten::fsio::stream::source_text(common::committed_config_file("ambient_authority"))
            .expect("read the authority");
    let Look::Is(config) = Format::Toml.read(&text) else {
        panic!("the authority did not parse");
    };
    // THE GATE IS SWITCHABLE, NOT OPTIONAL: the owner turned it off until a skill
    // adjudicates admission statements. Off is legal only while the authority says
    // so in its marker, which `committed_protected_declared` asserts, so a set that
    // silently vanished still reds here. Asserted in both states rather than
    // returned from in one (CLOUD-2059): the parsed set guards the authority
    // exactly when the owner's set is declared.
    let Look::Is(Node::List(protected)) = config.at("protected") else {
        panic!("the authority declares no protected set");
    };
    let guarded: Vec<String> = protected.iter().filter_map(Node::scalar).collect();
    assert_eq!(
        guarded.iter().any(|path| path == "batten.toml"),
        crate::common::committed_protected_declared(),
        "the policy authority is in its own protected set exactly while the owner's set \
         is declared: {guarded:?}"
    );
}

// ---------------------------------------------------------------------------
// The clock, as ambient authority (CLOUD-1170)
// ---------------------------------------------------------------------------
//
// **A clock is ambient authority in exactly this file's sense**: a value the
// process can reach for without anybody handing it over, whose answer is
// different every time it is asked. That is why these cases live here rather
// than in a stem of their own — the subject is the same one the file already
// owns, one capability over from an HTTP client.
//
// CLOUD-1170's acceptance asks that the instant be *"supplied, never read: no
// `SystemTime::now()` (or equivalent) on any evaluation path, **asserted rather
// than reviewed**"*. The scope in its middle clause is the whole design: the
// EVALUATION PATH, not the crate.
//
// **Why not a crate-wide ban.** `waiver.rs` states this repository's principle in
// its own words — *"The pin is not `no SystemTime::now()`, it is `no clock`"* —
// and the shape that matters is the boundary resolving ambient facts while the
// pure core decides. There are legitimate wall-clock reads at the boundary: a
// receipt's age, a waiver's expiry, a journal stamp. Every one would need a
// waiver saying nothing about evaluation, and a ban satisfied by thirteen
// waivers is paperwork. `sleep_ban.rs` earns its ban because a delay's
// annotation must name a BOUND that resolves; "this read is at the boundary" has
// no comparable obligation.
//
// **The bound, stated rather than claimed.** This is a lexical sweep, so it sees
// a DIRECT call and not an indirect one. `rules/scanning.md` records the
// same shape for its own case, and a claim of coverage this does not have would
// be that defect again. What closes it empirically is `board_receipts.rs`'s
// `the_same_instant_yields_the_same_verdict`: an indirect clock read on the
// evaluation path makes two runs over one tree disagree.

/// The wall-clock read. `Instant::now` is deliberately NOT here: it is monotonic
/// and answers "how long did that take", which is a measurement rather than an
/// input to a decision — `rules.rs`'s own cost census uses one.
const WALL_CLOCK: &str = "SystemTime::now";

/// The modules that build the policy input and decide over it.
///
/// Named rather than derived, and the three names are the argument. `facts.rs` is
/// the fact model: one that read a clock would put a non-reproducible value on
/// every input document. `rules.rs` holds `tree_document` and `project_paths` —
/// the projection, and the one place a clock could reach the tree surface without
/// any caller asking. `policy.rs` is the evaluator, where a clock could make a
/// verdict differ between two runs over identical bytes.
///
/// Every other module is either the boundary — which MAY read a clock, and does —
/// or downstream of the verdict.
const EVALUATION_PATH: &[&str] = &[
    "crates/batten-facts/src/facts.rs",
    "crates/batten/src/rules.rs",
    "crates/batten/src/policy.rs",
];

/// Whether `line` calls the wall clock, as opposed to naming it in prose.
///
/// Comments are excluded because these files DISCUSS the ban at length. A sweep
/// counting those would report the documentation as the violation, which is the
/// failure `rules/scanning.md` measures for the whole class:
/// `ci-local-parity` and `pipefail-grep-check` landed in the wrong bucket because
/// a string appeared in a comment.
fn calls_the_clock(line: &str) -> bool {
    let code = line.trim_start();
    if code.starts_with("//") || code.starts_with('*') {
        return false;
    }
    line.contains(WALL_CLOCK)
}

#[test]
fn the_evaluation_path_reads_no_wall_clock() {
    // Pointer-only per non-negotiable rule 4: a path and a line, never the source.
    let mut problems: Vec<String> = Vec::new();
    for path in EVALUATION_PATH {
        let source = batten::fsio::stream::source_text(at_root(path))
            .unwrap_or_else(|_| panic!("{path} is committed and readable"));
        for (index, line) in source.lines().enumerate() {
            if calls_the_clock(line) {
                problems.push(format!("{path}:{}", index + 1));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "the fact model, the projection and the evaluator must read no wall clock: a \
         verdict would then differ between two runs over identical bytes, which §6 \
         forbids and no `replay` fixture can pin. The instant is SUPPLIED — `hook \
         --instant` — and `receipt.rs` carries why a clock belongs at the boundary \
         (CLOUD-1170):\n  {}",
        problems.join("\n  ")
    );
}

#[test]
fn the_clock_sweep_reaches_the_files_it_claims_to() {
    // ANTI-VACUITY. The assertion above passes perfectly over a path that does not
    // exist and over a predicate that never matches: an empty sweep and a clean one
    // are byte-identical on the decision surface.
    for path in EVALUATION_PATH {
        let source = batten::fsio::stream::source_text(at_root(path))
            .unwrap_or_else(|_| panic!("{path} is committed and readable"));
        assert!(
            source.lines().count() > 100,
            "{path} is too short to be the module this gate names"
        );
    }
    assert!(
        calls_the_clock("    let now = std::time::SystemTime::now();"),
        "the predicate must recognise a wall-clock call, or the sweep reports clean \
         about a shape it cannot see"
    );
    assert!(
        !calls_the_clock("    // the engine calls no SystemTime::now on any path"),
        "and must not read a COMMENT as a call: these files discuss the ban, and \
         counting their prose would report the documentation as the violation"
    );
}

#[test]
fn the_boundary_still_reads_a_clock_somewhere() {
    // THE OTHER DIRECTION, and it makes the gate a statement about the SPLIT rather
    // than about abstinence. A crate with no clock read anywhere would not be this
    // design honoured — it would be a sweep that had stopped reaching the crate,
    // and the assertion above would pass for the wrong reason forever.
    let reads: usize = rust_sources()
        .into_iter()
        .filter(|path| {
            path.components()
                .any(|part| part.as_os_str() == std::ffi::OsStr::new("src"))
        })
        .map(|path| {
            let source =
                batten::fsio::stream::source_text(&path).expect("read a crate source file");
            source.lines().filter(|line| calls_the_clock(line)).count()
        })
        .sum();
    assert!(
        reads >= 5,
        "only {reads} wall-clock reads found across the crate — the boundary resolves \
         receipts, waivers and journal entries against a clock, so a number this low \
         means the sweep is not reaching the crate rather than that the reads are gone"
    );
}

/// THE BAN HAS NO WAIVER AND ONE OWNER (CLOUD-3135). Both ambient-authority
/// lints are `deny` in the workspace table (`forbid` collides with derive
/// macros: clap's `ValueEnum` emits `allow(clippy::style)`), and no
/// `#[expect]` or `#[allow]` of either exists in any crate but
/// `batten-ambient`, counted off the parsed syntax tree so a fixture's string
/// is never a waiver. A second owner is a diff to `OWNERS` here, never a
/// waiver written at a call site.
///
/// Fails by: either lint lowered below `deny`, a crate declaring its own
/// `[lints]`, or any waiver of either lint outside the owner.
#[test]
fn ambient_authority_is_waived_nowhere_but_its_one_owner() {
    const OWNERS: &[&str] = &["batten-ambient"];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("the workspace root");
    let workspace: toml::Table = batten::fsio::stream::source_text(root.join("Cargo.toml"))
        .expect("the workspace manifest")
        .parse()
        .expect("it parses");
    let clippy = &workspace["workspace"]["lints"]["clippy"];
    for lint in ["disallowed_types", "disallowed_methods"] {
        assert_eq!(clippy[lint].as_str(), Some("deny"), "{lint}");
    }
    let mut waived = Vec::new();
    for path in batten::git::tree_files(root).expect("the tracked files") {
        let owned = OWNERS
            .iter()
            .any(|owner| path.starts_with(&format!("crates/{owner}/")));
        if owned
            || !path.starts_with("crates/")
            || std::path::Path::new(&path)
                .extension()
                .is_none_or(|ext| ext != "rs")
        {
            continue;
        }
        let Ok(source) = batten::fsio::stream::source_text(root.join(&path)) else {
            continue;
        };
        for lint in ["clippy::disallowed_types", "clippy::disallowed_methods"] {
            let found =
                batten::codemod::lint_escapes(&source, batten::codemod::Edition::E2024, lint);
            if found > 0 {
                waived.push(format!("{path}: {found} waiver(s) of {lint}"));
            }
        }
    }
    assert!(
        waived.is_empty(),
        "ambient authority waived outside its owner:\n{}",
        waived.join("\n")
    );
    for entry in std::fs::read_dir(root.join("crates")).expect("the crates") {
        let dir = entry.expect("an entry").path();
        let name = dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let Ok(text) = batten::fsio::stream::source_text(dir.join("Cargo.toml")) else {
            continue;
        };
        let manifest: toml::Table = text.parse().expect("a crate manifest parses");
        let inherits = manifest
            .get("lints")
            .and_then(|lints| lints.get("workspace"))
            .and_then(toml::Value::as_bool)
            == Some(true);
        assert_eq!(
            inherits,
            !OWNERS.contains(&name.as_str()),
            "{name}: only an owner declares its own lints"
        );
    }
}

/// `unsafe` is banned in batten's own source, with ONE named exemption and no
/// other way in. Fails by:
/// - the root's `unsafe_code` lowered from `forbid` (`forbid` is the only
///   level no `#[allow]` or `#[expect]` inside a crate can lower);
/// - a workspace member that neither inherits the workspace lints nor sets
///   `forbid` itself (a new crate under `crates/` forgetting `[lints]`);
/// - any other tracked manifest (a tool, a vendored crate, anything added
///   later) without its own `forbid`, since only members inherit.
///
/// THE ONE EXEMPTION is `fuzz/`, the owner's ruling (16 Dec 2026): a
/// detached workspace whose `fuzz_target!` expands to an `extern "C"` entry
/// point. Dependencies (std, compio, nix, rustix) are outside batten's
/// source and outside this rule.
#[test]
fn every_manifest_forbids_unsafe_but_fuzz() {
    const EXEMPT: &[&str] = &["fuzz/Cargo.toml"];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("the workspace root");
    let read = |path: &str| -> toml::Table {
        batten::fsio::stream::source_text(root.join(path))
            .unwrap_or_else(|err| panic!("{path}: {err}"))
            .parse()
            .unwrap_or_else(|err| panic!("{path}: {err}"))
    };
    let forbids = |lints: Option<&toml::Value>| {
        lints
            .and_then(|lints| lints.get("rust"))
            .and_then(|rust| rust.get("unsafe_code"))
            .and_then(|level| level.as_str().or_else(|| level.get("level")?.as_str()))
            == Some("forbid")
    };
    let workspace = read("Cargo.toml");
    assert!(
        forbids(workspace.get("workspace").and_then(|ws| ws.get("lints"))),
        "the workspace's `unsafe_code` must stay `forbid`"
    );
    let mut open = Vec::new();
    let mut seen = 0_usize;
    for path in batten::git::tree_files(root).expect("the tracked files") {
        if path == "Cargo.toml" || !path.ends_with("Cargo.toml") || EXEMPT.contains(&path.as_str())
        {
            continue;
        }
        seen += 1;
        let manifest = read(&path);
        let lints = manifest.get("lints");
        let inherits = path.starts_with("crates/")
            && lints
                .and_then(|lints| lints.get("workspace"))
                .and_then(toml::Value::as_bool)
                == Some(true);
        if !inherits && !forbids(lints) {
            open.push(path);
        }
    }
    assert!(seen > 0, "no manifest was read: the walk is broken");
    assert!(
        open.is_empty(),
        "`unsafe` is not forbidden in:\n{}",
        open.join("\n")
    );
}
