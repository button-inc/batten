//! A nextest step keeps every case it finishes (CLOUD-2772): `step run` runs a
//! `cargo nextest run` with each case's pass written the moment it passes, so a run that stops — a failure, a kill —
//! resumes without re-running a case that passed over the same binary and
//! non-Rust inputs.

use crate::common;

/// The cross-head fixture: three library functions, one reading a template
/// the build includes, and a case for each beside one no record names. Each
/// case appends a line to its own count.
const SELECTED: &str = "const TEMPLATE: &str = include_str!(\"../tpl.txt\");\n\
    pub fn alpha() -> u8 { u8::from(!TEMPLATE.is_empty()) }\n\
    pub fn beta() -> u8 { 2 }\n\
    pub fn gamma() -> u8 { helper::three() }\n\
    #[cfg(test)]\nmod tests {\n\
    fn log(name: &str) {\n\
        use std::io::Write as _;\n\
        let dir = std::path::PathBuf::from(std::env::var(\"FIXTURE_LOG\").unwrap());\n\
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(name)).unwrap();\n\
        writeln!(file, \"ran\").unwrap();\n\
    }\n\
    #[test]\n    fn uses_alpha() {\n        log(\"uses_alpha\");\n        assert_eq!(super::alpha(), 1);\n    }\n\
    #[test]\n    fn uses_beta() {\n        log(\"uses_beta\");\n        assert_eq!(super::beta(), 2);\n    }\n\
    #[test]\n    fn uses_gamma() {\n        log(\"uses_gamma\");\n        assert_eq!(super::gamma(), 3);\n    }\n\
    #[test]\n    fn unrecorded() {\n        log(\"unrecorded\");\n    }\n}\n";

/// The fixture's second workspace package, which no sweep probes: what
/// `gamma` returns.
const HELPER: &str = "pub fn three() -> u8 { 3 }\n";

/// A committed checkout of the cross-head fixture with a `suite` step, and
/// the sweep's reach store seeded as a sweep over it would have sealed it:
/// each of `uses_alpha`, `uses_beta` and `uses_gamma` recorded running its
/// function and the shared helper, `uses_beta` reading `data.txt`, and
/// `unrecorded` absent.
fn selected_repo(name: &str) -> std::path::PathBuf {
    selected_repo_with(name, SELECTED)
}

/// [`selected_repo`] with `source` as the fixture's `src/lib.rs`, which must
/// keep [`SELECTED`]'s functions and cases.
fn selected_repo_with(name: &str, source: &str) -> std::path::PathBuf {
    selected_repo_keyed(name, source, batten::mutate::schema::DIGEST_VERSION)
}

/// [`selected_repo_with`] with its records sealed under a format stamped with
/// the selection-digest version `digest`.
fn selected_repo_keyed(name: &str, source: &str, digest: &str) -> std::path::PathBuf {
    selected_repo_in(name, source, digest, &[])
}

/// [`selected_repo_keyed`] with `extra` files written beside the fixture before
/// it is committed and sealed.
fn selected_repo_in(
    name: &str,
    source: &str,
    digest: &str,
    extra: &[(&str, &str)],
) -> std::path::PathBuf {
    selected_repo_sealed(
        name,
        source,
        (
            digest,
            batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
        ),
        extra,
    )
}

/// [`selected_repo_in`] with its format stamped with the selection-digest
/// version and the code-generation flags of `stamp`.
fn selected_repo_sealed(
    name: &str,
    source: &str,
    stamp: (&str, std::collections::BTreeMap<String, String>),
    extra: &[(&str, &str)],
) -> std::path::PathBuf {
    let repo = common::scratch_repo(name);
    let _ = common::scratch_state_root();
    let base = || {
        batten::state::repo_state_dir(&repo)
            .expect("the state dir")
            .join("mutate")
            .join("schema")
            .join("reach")
    };
    let ids = |root: &std::path::Path| {
        crate::common::commit_all(root, "seed");
        batten::mutate::schema::resource_ids(
            &batten_ambient::host::HostEnv::default(),
            &batten::git::WorktreeRoot::at(root).expect("the fixture's tree"),
        )
        .expect("the fixture's content ids")
    };
    seed_selected(&repo, &base(), (source, stamp, extra), &ids);
    repo
}

/// [`selected_repo_sealed`] as a plain tree, no repository: its reach store
/// beside it ([`reach_beside`]) and its content ids each file's text
/// ([`tree_ids`]), handed to the decision as data.
fn selected_tree_sealed(
    name: &str,
    source: &str,
    stamp: (&str, std::collections::BTreeMap<String, String>),
    extra: &[(&str, &str)],
) -> std::path::PathBuf {
    // A SCRATCH TREE HAS NO MACHINE CRASH TO SURVIVE (CLOUD-2904): its
    // seals publish atomically without waiting for the disk.
    batten::durable::unsynced_in_this_process();
    let root = common::scratch(name);
    seed_selected(
        &root,
        &reach_beside(&root),
        (source, stamp, extra),
        &|root: &std::path::Path| tree_ids(root),
    );
    root
}

/// [`selected_tree_sealed`] over [`SELECTED`] as the current formula stamps it.
fn selected_tree(name: &str) -> std::path::PathBuf {
    selected_tree_with(name, SELECTED)
}

/// [`selected_tree`] with the dependency index its seal built: one index a
/// census, as a sweep's own census holds it (CLOUD-2904).
fn selected_tree_indexed(
    name: &str,
) -> (std::path::PathBuf, batten::mutate::schema::DependencyIndex) {
    batten::durable::unsynced_in_this_process();
    let root = common::scratch(name);
    let index = seed_selected(
        &root,
        &reach_beside(&root),
        (
            SELECTED,
            (
                batten::mutate::schema::DIGEST_VERSION,
                batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
            ),
            &[],
        ),
        &|root: &std::path::Path| tree_ids(root),
    );
    (root, index)
}

/// [`selected_tree`] with `source` as its `src/lib.rs`.
fn selected_tree_with(name: &str, source: &str) -> std::path::PathBuf {
    selected_tree_sealed(
        name,
        source,
        (
            batten::mutate::schema::DIGEST_VERSION,
            batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
        ),
        &[],
    )
}

/// The reach store of the plain tree at `root`: a sibling directory, so no
/// file of it is in the tree's content ids.
fn reach_beside(root: &std::path::Path) -> std::path::PathBuf {
    let mut name = root.file_name().expect("a named tree").to_os_string();
    name.push(".reach");
    root.with_file_name(name)
}

/// Every file under `root` by its path, its id its text: what a content id
/// is to the decision, an opaque value that moves when the bytes do.
fn tree_ids(root: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    fn walk(
        root: &std::path::Path,
        dir: &std::path::Path,
        ids: &mut std::collections::BTreeMap<String, String>,
    ) {
        for entry in std::fs::read_dir(dir).expect("read the tree").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, ids);
            } else if let Ok(text) = batten::fsio::stream::source_text(&path) {
                let rel = path.strip_prefix(root).expect("under the tree");
                ids.insert(rel.to_string_lossy().replace('\\', "/"), text);
            }
        }
    }
    let mut ids = std::collections::BTreeMap::new();
    walk(root, root, &mut ids);
    ids
}

/// A format's selection-digest version and code-generation flags, as a seal
/// stamps them.
type Stamp<'a> = (&'a str, std::collections::BTreeMap<String, String>);

/// Write the cross-head fixture at `repo`, take its content ids with `ids`,
/// and seal its three recorded cases into the reach store at `base`.
fn seed_selected(
    repo: &std::path::Path,
    base: &std::path::Path,
    (source, stamp, extra): (&str, Stamp<'_>, &[(&str, &str)]),
    ids: &dyn Fn(&std::path::Path) -> std::collections::BTreeMap<String, String>,
) -> batten::mutate::schema::DependencyIndex {
    seed_selected_reading(repo, base, (source, stamp, extra), ids, "data.txt\n")
}

/// [`seed_selected`] with `uses_beta` recorded reading `beta_read`: the
/// paths it read, one a line, a directory's listing among them.
fn seed_selected_reading(
    repo: &std::path::Path,
    base: &std::path::Path,
    (source, stamp, extra): (&str, Stamp<'_>, &[(&str, &str)]),
    ids: &dyn Fn(&std::path::Path) -> std::collections::BTreeMap<String, String>,
    beta_read: &str,
) -> batten::mutate::schema::DependencyIndex {
    use batten::mutate::schema;
    let (digest, flags) = stamp;
    for (path, text) in extra {
        common::write(repo, path, text);
    }
    common::write(
        repo,
        "Cargo.toml",
        "[package]\nname = \"fix\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [dependencies]\nhelper = { path = \"helper\" }\n\n[workspace]\nmembers = [\"helper\"]\n",
    );
    common::write(repo, "src/lib.rs", source);
    common::write(
        repo,
        "helper/Cargo.toml",
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    common::write(repo, "helper/src/lib.rs", HELPER);
    common::write(
        repo,
        "Cargo.lock",
        "# This file is automatically @generated by Cargo.\n\
         # It is not intended for manual editing.\nversion = 4\n\n\
         [[package]]\nname = \"fix\"\nversion = \"0.1.0\"\ndependencies = [\n \"helper\",\n]\n\n\
         [[package]]\nname = \"helper\"\nversion = \"0.1.0\"\n",
    );
    common::write(repo, ".gitignore", "target/\n");
    common::write(repo, "tpl.txt", "a template\n");
    common::write(repo, "data.txt", "a runtime fixture\n");
    common::write(
        repo,
        "batten.toml",
        "version = 1\n\n[[step]]\nid = \"suite\"\ninputs = [\".\"]\n\
         tools = [[\"cargo\", \"--version\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"FIXTURE_LOG\", \"--exclude\", \"FIXTURE_FAIL\", \"--\", \"RUST*\", \"CARGO_*\", \"CI\", \"HOME\", \"FIXTURE_LOG\", \"FIXTURE_FAIL\"]]\njournal = \"nextest\"\n",
    );
    let format = schema::Format {
        dirs: [(String::from("fix"), String::new())].into(),
        probed: [String::from("src/lib.rs")].into(),
        flags,
        digest: digest.to_owned(),
        ..schema::Format::default()
    };
    // THE TREE IS TAKEN FIRST: a repository's index reads what is committed.
    let resources = ids(repo);
    let index = schema::dependency_index(
        &schema::Sources::new(&batten_ambient::host::HostEnv::default().sealed(), repo),
        &format,
    )
    .expect("index the fixture");
    common::write(base, "tree", "seed");
    for (case, function, read) in [
        ("uses_alpha", "alpha", ""),
        ("uses_beta", "beta", beta_read),
        ("uses_gamma", "gamma", ""),
    ] {
        let mut depends = String::from("D-\n");
        for name in [case, function, "log"] {
            let digests = index.digests_of(name);
            assert!(!digests.is_empty(), "{name} is probed");
            for digest in digests {
                depends.push('F');
                depends.push_str(&digest);
                depends.push('\n');
            }
        }
        let dir = base.join(case);
        common::write(&dir, "case", &format!("tests::{case}\tfix"));
        common::write(&dir, "over", "seed");
        common::write(&dir, "done", "0");
        common::write(&dir, "read", read);
        // A SEALED RECORD NAMES WHO SEALED IT (CLOUD-2904): one naming none
        // is never read back.
        depends.push_str("Pfrom fixture engine seed 1@1\n");
        common::write(&dir, "depends", &depends);
    }
    assert_eq!(
        schema::seal_tested_with(
            &batten_facts::unit_store::OnDisk,
            base,
            &schema::Sources::new(&batten_ambient::host::HostEnv::default().sealed(), repo),
            &resources,
            &format,
            Some(&index)
        )
        .expect("seal"),
        (3, 3),
        "every recorded case takes a selection digest"
    );
    index
}

/// Across heads, a case recorded by the sweep reruns only when something it
/// ran moved: an edit to a function nothing recorded calls reruns none of
/// them, an edit to one case's function reruns that case, and a case with no
/// record reruns on every head.
///
/// Fails by: a recorded case rerun over an edit it never reached (the
/// dependency key unread, or keyed on the binary), a case skipped over an edit
/// to a function it ran (a stale pass reused), or an unrecorded case skipped.
#[test]
fn a_recorded_case_reruns_only_when_a_function_it_ran_moved() {
    let repo = selected_tree("step-select-fn");
    let first = judged(&repo, "");
    assert_unrecorded_unheld(&first);
    common::write(
        &repo,
        "src/lib.rs",
        &SELECTED.replace("#[cfg(test)]", "pub fn delta() -> u8 { 4 }\n#[cfg(test)]"),
    );
    let unreached = judged(&repo, "");
    assert_eq!(
        keys(&unreached),
        keys(&first),
        "a function no recorded case reaches reruns none of them: {unreached:?}"
    );
    assert_unrecorded_unheld(&unreached);
    common::write(
        &repo,
        "src/lib.rs",
        &SELECTED.replace(
            "pub fn beta() -> u8 { 2 }",
            "pub fn beta() -> u8 { std::hint::black_box(2) }",
        ),
    );
    let edited = judged(&repo, "");
    let [alpha, _, gamma] = keys(&first);
    let held = |case: &str| {
        edited
            .held
            .get(&(format!("tests::{case}"), String::from("fix")))
            .cloned()
    };
    assert_eq!(
        (held("uses_alpha"), held("uses_gamma")),
        (Some(alpha), Some(gamma)),
        "an edit to the function one case ran reruns no other: {edited:?}"
    );
    assert_eq!(
        held("uses_beta"),
        None,
        "an edit to the function one case ran reruns that case: {edited:?}"
    );
    assert_unrecorded_unheld(&edited);
}

/// The fixture's source with an unrelated `other::is_empty` beside it, whose
/// signature and body are `header` and `body`: a function sharing a name
/// `alpha` calls (`TEMPLATE.is_empty()`) that no recorded case runs. Only
/// `unrecorded` calls it, so it stays in the test binary: unlinked, a body
/// edit left the binary byte-identical and no case ran under either keying.
fn with_same_named(header: &str, body: &str) -> String {
    SELECTED
        .replace(
            "#[cfg(test)]",
            &format!(
                "pub mod other {{ pub fn is_empty() -> {header} {{ {body} }} }}\n#[cfg(test)]"
            ),
        )
        .replace(
            "log(\"unrecorded\");",
            "log(\"unrecorded\");\n        let _ = super::other::is_empty();",
        )
}

/// B18 (CLOUD-2904 round 3; step 1, #1276): a comment or a body edit in a
/// function that only SHARES a name a recorded case calls reruns nothing; a
/// signature edit in it, which can change where the call lands, reruns the
/// case calling that name.
///
/// Fails by: a same-named function keyed on its text (a comment in any
/// `fn new` moved 97.5% of selection reaches) or on its whole body (one edit
/// in `DeclaredEnv::keys` dropped 4064 of 5625 sealed cases at `a52495a`,
/// every case calling any `.keys()`), or not keyed at all (the signature edit
/// reruns nothing).
#[test]
fn a_same_named_functions_body_edit_reruns_no_case_its_signature_does() {
    // THE STEP KEY OVER A COMMENT is the binary's (a comment rebuilds a
    // byte-identical binary, so the whole step hits and even `unrecorded`
    // does not run): `an_identical_test_binary_runs_no_case` asserts that.
    // Here, the selection decision each edit reaches.
    let repo = selected_tree_with("step-select-same", &with_same_named("bool", "true"));
    let first = judged(&repo, "");
    common::write(
        &repo,
        "src/lib.rs",
        &with_same_named("/* a note */ bool", "true"),
    );
    let commented = judged(&repo, "");
    assert_eq!(
        keys(&commented),
        keys(&first),
        "a comment in a same-named function reruns none: {commented:?}"
    );
    common::write(&repo, "src/lib.rs", &with_same_named("bool", "false"));
    let body = judged(&repo, "");
    assert_eq!(
        keys(&body),
        keys(&first),
        "a body edit in a same-named function no case ran reruns none: {body:?}"
    );
    assert_unrecorded_unheld(&body);
    common::write(&repo, "src/lib.rs", &with_same_named("u8", "0"));
    let signature = judged(&repo, "");
    let alpha = (String::from("tests::uses_alpha"), String::from("fix"));
    assert_ne!(
        signature.held.get(&alpha),
        Some(&keys(&first)[0]),
        "a signature edit in it reruns the case calling its name: {signature:?}"
    );
}

/// A record that MOVED under another digest version is reported as that
/// version, never as `tested digest moved`, so a key-formula change cannot
/// pass for code edits (#1276, 10 Dec: 7956 drops nobody could attribute);
/// one whose digest the current formula still reproduces is held, the label
/// being no input of a digest.
///
/// Fails by: a moved record under another label read as moved code, or a
/// held one dropped for its label.
#[test]
fn a_record_moved_under_another_digest_version_is_counted_as_that() {
    let repo = selected_tree_sealed(
        "step-select-version",
        SELECTED,
        (
            "tc1",
            batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
        ),
        &[],
    );
    common::write(&repo, "data.txt", "the fixture moved\n");
    let census = judged(&repo, "").census;
    assert_eq!(
        (census.sealed, census.held, census.version, census.moved),
        (3, 2, 1, 0),
        "held 2 of 3 sealed, 1 other digest version, 0 tested digest moved: {census:?}"
    );
}

/// A format written before the digest stamp (`""`) is judged by its digests,
/// never dropped whole: records it holds that the current formula reproduces
/// are held (#1276, 10 Dec: lap 8a65bc2's census dropped all 12547 as `other
/// digest version`, every one keyed under the current formula, the A/B at
/// 53c156e had held all of them).
///
/// Fails by: an unstamped format's records dropped as another version.
#[test]
fn an_unstamped_format_is_judged_by_its_digests() {
    let repo = selected_tree_sealed(
        "step-select-unstamped",
        SELECTED,
        (
            "",
            batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
        ),
        &[],
    );
    let census = judged(&repo, "").census;
    assert_eq!(
        (census.sealed, census.held, census.version),
        (3, 3, 0),
        "held 3 of 3 sealed, 0 other digest version: {census:?}"
    );
}

/// The compiler `-vV` every in-process judgement keys its build half on: the
/// decision under test never asks `rustc`, so a fixed answer stands in for it.
const COMPILER: &[u8] = b"rustc 1.100.1 (fixture)\nhost: x86_64-unknown-linux-gnu\n";

/// What selection decides over `repo`'s reach store as its tree stands, under
/// the environment digest `env`: the same [`batten::mutate::resume::held_census`]
/// a journaled step's `select` calls, in-process, its build half keyed on
/// [`COMPILER`].
fn judged(repo: &std::path::Path, env: &str) -> batten::mutate::resume::Judged {
    use batten::mutate::resume;
    batten::durable::unsynced_in_this_process();
    let resources = tree_ids(repo);
    resume::held_census_in(
        &batten::loader::config::ParseCache::off(),
        &batten_facts::unit_store::OnDisk,
        repo,
        &reach_beside(repo),
        &resources,
        env,
        || Ok(resume::case_build_digest_with(&resources, COMPILER)),
    )
    .expect("judge the reach store")
}

/// [`judged`]'s census lines, sorted, under no declared variable.
fn census(repo: &std::path::Path) -> Vec<String> {
    let mut lines = judged(repo, "").lines;
    lines.sort();
    lines
}

/// The pass key of each of the fixture's three recorded cases, in
/// [`SELECTED`]'s order: what a journaled step reruns a case on.
fn keys(judged: &batten::mutate::resume::Judged) -> [String; 3] {
    ["uses_alpha", "uses_beta", "uses_gamma"].map(|case| {
        judged
            .held
            .get(&(format!("tests::{case}"), String::from("fix")))
            .cloned()
            .unwrap_or_else(|| panic!("{case} is keyed: {judged:?}"))
    })
}

/// No pass key for `unrecorded`, which no sweep sealed: it reruns on every
/// head, whatever the others hold.
fn assert_unrecorded_unheld(judged: &batten::mutate::resume::Judged) {
    assert!(
        judged
            .held
            .keys()
            .all(|(name, _)| name != "tests::unrecorded"),
        "{judged:?}"
    );
}

/// Every one of the three recorded cases reruns: no pass key `before` held
/// is keyed again `after`.
fn assert_every_case_reruns(before: &[String; 3], after: &[String; 3]) {
    for (was, now) in before.iter().zip(after) {
        assert_ne!(was, now, "{before:?} -> {after:?}");
    }
}

/// The dump lines of the fixture's three sealed cases, each with its class
/// and moved part.
fn dumped(alpha: &str, beta: &str, gamma: &str) -> [String; 3] {
    let line = |class_part: &str, case: &str| format!("{class_part}\ttests::{case}\tfix");
    let mut lines = [
        line(alpha, "uses_alpha"),
        line(beta, "uses_beta"),
        line(gamma, "uses_gamma"),
    ];
    lines.sort();
    lines
}

/// Replace `from` with `to` in the fixture's `src/lib.rs`, as [`SELECTED`]
/// wrote it.
fn edit_lib(repo: &std::path::Path, from: &str, to: &str) {
    assert!(SELECTED.contains(from), "the fixture holds {from}");
    common::write(repo, "src/lib.rs", &SELECTED.replace(from, to));
}

/// KEY MODEL 2a (#1276, 10 Dec): an edit to a function one case ran leaves
/// that case unread (its recorded function is gone) and every other held.
///
/// Fails by: the edit holding the case that ran it, or moving another.
#[test]
fn key_a_ran_function_edit_unreads_its_case_alone() {
    let repo = selected_tree("step-key-ran");
    edit_lib(
        &repo,
        "pub fn beta() -> u8 { 2 }",
        "pub fn beta() -> u8 { 1 + 1 }",
    );
    assert_eq!(census(&repo), dumped("held\t-", "unread\tran", "held\t-"));
}

/// KEY MODEL 2g (#1276, 10 Dec): a committed file no case read moves no case,
/// the class that read "everything moved" when keys held the whole tree.
///
/// Fails by: any case moved by a file it never read.
#[test]
fn key_an_unread_file_moves_no_case() {
    let repo = selected_tree("step-key-unread");
    common::write(&repo, "notes.md", "a file no case reads\n");
    assert_eq!(census(&repo), dumped("held\t-", "held\t-", "held\t-"));
}

/// KEY MODEL 2a, 2c (#1276, 10 Dec): a function moved whole to another file,
/// its body unchanged, is still found by the digest its case recorded; the
/// one case whose own text names it through the new `use` moves, and no other.
/// The census of the d50ed32 lap read 5,137 records unread after the module
/// cuts moved functions to new files, and every test of a file moved when
/// any of its `use` lines did.
///
/// Fails by: the moved function's probe absent from the index (its case
/// unread), or a `use` binding one function taken into every test's text.
#[test]
fn key_a_function_moved_to_another_file_moves_only_the_case_naming_it() {
    let repo = selected_tree("step-key-moved");
    edit_lib(
        &repo,
        "pub fn beta() -> u8 { 2 }",
        "mod more;\npub use more::beta;",
    );
    common::write(&repo, "src/more.rs", "pub fn beta() -> u8 { 2 }\n");
    assert_eq!(census(&repo), dumped("held\t-", "moved\town", "held\t-"));
}

/// KEY MODEL 5 (#1276, 10 Dec): a format stamped with another label, over the
/// same digests, moves nothing: the label names a formula change, and the
/// digests a changed formula takes move by themselves.
///
/// Fails by: the label dropping every record as another digest version.
#[test]
fn key_another_label_over_the_same_digests_moves_nothing() {
    let repo = selected_tree_sealed(
        "step-key-label",
        SELECTED,
        (
            "tc9",
            batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
        ),
        &[],
    );
    let judged = judged(&repo, "");
    let mut lines = judged.lines.clone();
    lines.sort();
    assert_eq!(lines, dumped("held\t-", "held\t-", "held\t-"));
    assert_eq!(judged.census.version, 0, "{judged:?}");
    assert_eq!(judged.census.held, 3, "{judged:?}");
}

/// KEY MODEL 3b (#1276, 10 Dec): a version bump in a workspace package no
/// case's package depends on reruns nothing: a package's fold reads its own
/// dependency closure, never the whole lockfile.
///
/// Fails by: the lockfile or a manifest keyed whole, so every case reruns.
#[test]
fn key_a_package_outside_every_closure_reruns_nothing() {
    let repo = selected_tree("step-key-outside");
    let manifest =
        batten::fsio::stream::source_text(repo.join("Cargo.toml")).expect("the manifest");
    common::write(
        &repo,
        "Cargo.toml",
        &manifest.replace(
            "members = [\"helper\"]",
            "members = [\"helper\", \"other\"]",
        ),
    );
    let other = |version: &str| {
        common::write(
            &repo,
            "other/Cargo.toml",
            &format!("[package]\nname = \"other\"\nversion = \"{version}\"\nedition = \"2024\"\n"),
        );
        common::write(&repo, "other/src/lib.rs", "pub fn four() -> u8 { 4 }\n");
        let lock =
            batten::fsio::stream::source_text(repo.join("Cargo.lock")).expect("the lockfile");
        let kept: String = lock
            .split("\n[[package]]\nname = \"other\"")
            .next()
            .unwrap_or("")
            .to_owned();
        common::write(
            &repo,
            "Cargo.lock",
            &format!(
                "{}\n[[package]]\nname = \"other\"\nversion = \"{version}\"\n",
                kept.trim_end()
            ),
        );
    };
    other("0.1.0");
    let before = judged(&repo, "");
    other("0.2.0");
    let after = judged(&repo, "");
    // Only `unrecorded`, which no record holds, runs again.
    assert_eq!(keys(&after), keys(&before), "{after:?}");
    assert_unrecorded_unheld(&after);
}

/// KEY MODEL 3a (#1276, 10 Dec): a toolchain pin is every case's input, so
/// adding one reruns every case.
///
/// Fails by: the toolchain pin read by no key.
#[test]
fn key_a_toolchain_pin_reruns_every_case() {
    let repo = selected_tree("step-key-toolchain");
    let before = judged(&repo, "");
    common::write(
        &repo,
        "rust-toolchain.toml",
        &format!("[toolchain]\nchannel = \"{TOOLCHAIN}\"\n"),
    );
    let after = judged(&repo, "");
    assert_every_case_reruns(&keys(&before), &keys(&after));
    assert_unrecorded_unheld(&after);
}

/// The toolchain this repository pins, which the fixture names again.
const TOOLCHAIN: &str = "1.100.1";

/// KEY MODEL 5 (#1276, 10 Dec): a code-generation flag the sealing run did not
/// carry drops every record as built under other flags.
///
/// Fails by: a flag change read as held.
#[test]
fn key_a_build_flag_drops_every_record_as_other_flags() {
    let mut sealed_under =
        batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off());
    sealed_under.insert(
        String::from("RUSTFLAGS"),
        String::from("-Cdebug-assertions=on"),
    );
    let repo = selected_tree_sealed(
        "step-key-flags",
        SELECTED,
        (batten::mutate::schema::DIGEST_VERSION, sealed_under),
        &[],
    );
    let judged = judged(&repo, "");
    assert_eq!(
        (
            judged.census.sealed,
            judged.census.held,
            judged.census.flags
        ),
        (3, 0, 3),
        "held 0 of 3 sealed, 3 other flags: {judged:?}"
    );
}

/// KEY MODEL 2l (#1276, 10 Dec): a new build of the same engine source moves
/// nothing: the key hashes what a case read, never the engine's bytes, so a
/// re-pin to a rebuilt engine keeps every pass.
///
/// THE DECISION TAKES NO ENGINE: [`batten::mutate::resume::held_census_with`]
/// is handed the tree, the environment digest and the build half, and reads
/// neither `current_exe` nor any path of the running binary, so a judgement
/// in another process (this one, whose bytes differ from the CLI's) over a
/// byte no case reads holds every record under the same pass key.
///
/// Fails by: the engine's own bytes or path read into a key or a format.
#[test]
fn key_a_rebuilt_engine_of_the_same_source_moves_nothing() {
    let repo = selected_tree("step-key-engine");
    let before = judged(&repo, "");
    common::write(&repo, "unread.txt", "no case read this\n");
    let after = judged(&repo, "");
    let mut lines = after.lines.clone();
    lines.sort();
    assert_eq!(lines, dumped("held\t-", "held\t-", "held\t-"));
    assert_eq!(keys(&after), keys(&before));
}

/// Re-seal the plain tree's records over it as it stands, as
/// [`selected_tree_sealed`] did.
fn reseal_tree(root: &std::path::Path) {
    use batten::mutate::schema;
    let format = schema::Format {
        dirs: [(String::from("fix"), String::new())].into(),
        probed: [String::from("src/lib.rs")].into(),
        flags: schema::build_flags(&batten::loader::config::ParseCache::off()),
        digest: schema::DIGEST_VERSION.to_owned(),
        ..schema::Format::default()
    };
    schema::seal_tested(
        &batten_ambient::host::HostEnv::default().sealed(),
        &batten_facts::unit_store::OnDisk,
        &reach_beside(root),
        root,
        &tree_ids(root),
        &format,
    )
    .expect("reseal");
}

/// KEY MODEL 2f (#1276, 10 Dec): a file a ran item holds by an include moves
/// the case at its compiled part, which keys the includes of what it ran and
/// defined.
///
/// Fails by: the include's content read by no part, so the case holds over a
/// rebuilt constant.
#[test]
fn key_an_included_file_moves_the_case_including_it() {
    let repo = selected_tree("step-key-include");
    common::write(&repo, "tpl.txt", "the template moved\n");
    assert_eq!(
        census(&repo),
        dumped("moved\tcompiled", "held\t-", "held\t-")
    );
}

/// A recorded case that listed a directory is keyed on that listing (CLOUD-2842):
/// a file of it edited in place leaves the case held, and a file added to it
/// moves the case at its read, and no other.
///
/// IN PROCESS (CLOUD-2904): the case seeded a toy crate, ran it traced twice
/// and counted its runs, 3.4 s solo; here the record reads the directory and
/// the census is taken over the tree as data.
///
/// Fails by: the listing unkeyed, so a file added to the directory leaves the
/// reader held; or the directory keyed on its files' bytes, so an edit inside
/// one moves it.
#[test]
fn key_a_listed_directory_moves_its_reader_on_a_file_added() {
    batten::durable::unsynced_in_this_process();
    let repo = common::scratch("step-key-listing");
    seed_selected_reading(
        &repo,
        &reach_beside(&repo),
        (
            SELECTED,
            (
                batten::mutate::schema::DIGEST_VERSION,
                batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
            ),
            &[("fixtures/a.txt", "a fixture\n")],
        ),
        &|root: &std::path::Path| tree_ids(root),
        "fixtures\n",
    );
    assert_eq!(census(&repo), dumped("held\t-", "held\t-", "held\t-"));
    common::write(&repo, "fixtures/a.txt", "the fixture's bytes moved\n");
    assert_eq!(
        census(&repo),
        dumped("held\t-", "held\t-", "held\t-"),
        "a listing names its files, not their bytes"
    );
    common::write(&repo, "fixtures/new.txt", "an added fixture\n");
    assert_eq!(
        census(&repo),
        dumped("held\t-", "moved\tread", "held\t-"),
        "a file added to the directory moves its reader alone"
    );
}

/// KEY MODEL 2j (#1276, 11 Dec, inverted at tc4): a file held by an include in
/// a function the case names but never ran moves nothing: a function it did
/// not run is keyed by its signature (tc2), and the include is its body.
///
/// Fails by: an unran function's include keyed for the case.
#[test]
fn key_an_include_in_a_named_unran_function_moves_nothing() {
    let source = SELECTED
        .replace(
            "pub fn beta() -> u8 { 2 }\n",
            "pub fn beta() -> u8 { 2 }\n    \
             pub fn epsilon() -> &'static str { include_str!(\"../eps.txt\") }\n",
        )
        .replace(
            "assert_eq!(super::alpha(), 1);",
            "if super::alpha() == 0 { let _ = super::epsilon(); }\n        \
             assert_eq!(super::alpha(), 1);",
        );
    let repo = selected_tree_with("step-key-named-include", &source);
    common::write(&repo, "eps.txt", "an include no run reached\n");
    assert_eq!(census(&repo), dumped("held\t-", "held\t-", "held\t-"));
}

/// KEY MODEL 2j, A SAME-NAMED FUNCTION'S INCLUDE (#1276, 11 Dec): a function
/// the case never ran is keyed by its signature, its body never (`tc2`), and
/// a file its body includes is its body. Step 5 measured 283 records moved at
/// `includes` between `53c156e` and `d50ed32`: `Derived::at` includes
/// `schema.rs`, so every case reaching any `at` keyed `schema.rs`.
///
/// Fails by: an unran same-named function's include keyed for the case.
#[test]
fn key_an_include_in_a_same_named_function_never_run_moves_nothing() {
    let source = SELECTED
        .replace(
            "pub fn beta() -> u8 { 2 }\n",
            "pub fn beta() -> u8 { 2 }\n    \
             pub mod store { pub fn at() -> &'static str { include_str!(\"../store.txt\") } }\n    \
             pub mod other { pub fn at() -> u8 { 1 } }\n",
        )
        .replace(
            "assert_eq!(super::alpha(), 1);",
            "assert_eq!(super::other::at(), 1);\n        assert_eq!(super::alpha(), 1);",
        );
    let repo = selected_tree_sealed(
        "step-key-same-named-include",
        &source,
        (
            batten::mutate::schema::DIGEST_VERSION,
            batten::mutate::schema::build_flags(&batten::loader::config::ParseCache::off()),
        ),
        &[("store.txt", "what store::at holds\n")],
    );
    common::write(&repo, "store.txt", "store::at's file moved\n");
    assert_eq!(census(&repo), dumped("held\t-", "held\t-", "held\t-"));
}

/// KEY MODEL 2h (#1276, 10 Dec): a sealed record with no traced reads keys on
/// the whole tree, so a byte no case reads moves it, and it alone.
///
/// Fails by: the tree's ids read by no part of an untraced record's key.
#[test]
fn key_an_untraced_record_moves_on_any_byte() {
    let repo = selected_tree("step-key-untraced");
    // Untraced, and its digest dropped so the seal takes it again: a record
    // whose digest stands is never re-sealed.
    let alpha = reach_beside(&repo).join("uses_alpha");
    std::fs::remove_file(alpha.join("read")).expect("untrace alpha's record");
    std::fs::remove_file(alpha.join("tested")).expect("drop alpha's digest");
    // AN UNTRACED RECORD HOLDS OVER ITS OWN TREE.
    common::write(&repo, "unread.txt", "the tree it was sealed over\n");
    reseal_tree(&repo);
    assert_eq!(census(&repo), dumped("held\t-", "held\t-", "held\t-"));
    common::write(&repo, "unread.txt", "no case read this\n");
    assert_eq!(
        census(&repo),
        dumped("moved\tuntraced", "held\t-", "held\t-")
    );
}

/// KEY MODEL 4 (#1276, 10 Dec): a variable the row declares is every case's
/// input, so another value reruns every case while the census holds them
/// all: the variable keys the pass, never the selection digest.
///
/// Fails by: the declared environment read by no key.
#[test]
fn key_a_declared_variable_reruns_every_case() {
    use batten::mutate::resume;
    let repo = selected_tree("step-key-env");
    let declared = resume::journal_env(&batten::loader::config::ParseCache::off(), &repo);
    let env = |value: &str| {
        let vars = [(
            std::ffi::OsString::from("RUST_MIN_STACK"),
            std::ffi::OsString::from(value),
        )];
        resume::env_digest(vars.into_iter(), &declared)
    };
    let before = judged(&repo, &env("8388608"));
    let after = judged(&repo, &env("8388609"));
    assert_eq!(after.census.held, 3, "held 3 of 3 sealed: {after:?}");
    assert_every_case_reruns(&keys(&before), &keys(&after));
}

/// KEY MODEL 3b (#1276, 10 Dec): the manifest of a package in a case's
/// dependency closure is its input, so a feature added to it reruns every
/// case of a package depending on it while the census holds them all.
///
/// Fails by: the closure's manifests read by no fold.
#[test]
fn key_a_manifest_in_the_closure_reruns_its_cases() {
    let repo = selected_tree("step-key-manifest");
    let before = judged(&repo, "");
    common::write(
        &repo,
        "helper/Cargo.toml",
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [features]\nextra = []\n",
    );
    let after = judged(&repo, "");
    assert_eq!(after.census.held, 3, "held 3 of 3 sealed: {after:?}");
    assert_every_case_reruns(&keys(&before), &keys(&after));
}

/// A SEALED DIGEST IS PINNED (10 Dec): `0acb7d1` hashed the version label in
/// place of the bytes every record was sealed with, and all 12,547 records
/// sealed at 12:51 read as moved, though nothing they read had changed (lap on
/// `d50ed32`). A seal and a census by the same engine always agree, so only a
/// recorded value catches a change to the digest's bytes. A change that is
/// meant to re-key every record updates this literal and says which records
/// it invalidates and why.
///
/// Fails by: any change to what a selection digest hashes, a label among them.
#[test]
fn a_sealed_selection_digest_is_the_recorded_one() {
    let repo = selected_repo("step-select-pinned-digest");
    let base = batten::state::repo_state_dir(&repo)
        .expect("the state dir")
        .join("mutate")
        .join("schema")
        .join("reach");
    let sealed: std::collections::BTreeMap<String, String> =
        batten::mutate::schema::sealed_cases(&batten_facts::unit_store::OnDisk, &base)
            .into_iter()
            .map(|record| (record.case.0, record.tested))
            .collect();
    assert_eq!(
        sealed.get("tests::uses_alpha").map(String::as_str),
        Some(PINNED_ALPHA),
        "{sealed:?}"
    );
}

/// `uses_alpha`'s selection digest over [`SELECTED`], sealed by the `tc1`
/// bytes every record before `0acb7d1` carried.
const PINNED_ALPHA: &str = "d34d45f663f2b730d87fb5c5aca460d3777f15a325e51b7fb159141c8dd0efb1";

/// THE FORMULA IS PINNED WHERE IT BRANCHES (#1276, 11 Dec): `f46c3d7` keyed a
/// `use` by what it binds and probed a new source of a probed package, which
/// moved 11,977 of the 12,547 records sealed at 12:51 over their own tree,
/// while [`PINNED_ALPHA`]'s fixture (no `use`, one file) held, and
/// [`batten::mutate::schema::DIGEST_VERSION`] stayed `tc2`, so the census
/// called a formula change 11,977 code edits. This fixture has both. A change
/// that fails it moves the label (see `DIGEST_VERSION`), then re-pins.
///
/// Fails by: a change to how a `use` or an unlisted source file is keyed,
/// made without re-pinning.
#[test]
fn a_selection_digest_over_uses_and_files_is_the_recorded_one() {
    let source = SELECTED
        .replace(
            "#[cfg(test)]\nmod tests {\n",
            "mod extra;\n#[cfg(test)]\nmod tests {\n    use super::extra::delta;\n",
        )
        .replace(
            "assert_eq!(super::beta(), 2);",
            "assert_eq!(super::beta(), 2);\n        assert_eq!(delta(), 4);",
        );
    assert_ne!(source, SELECTED, "the fixture carries a use and a module");
    let repo = selected_repo_in(
        "step-select-pinned-uses",
        &source,
        batten::mutate::schema::DIGEST_VERSION,
        &[("src/extra.rs", "pub fn delta() -> u8 { 4 }\n")],
    );
    let base = batten::state::repo_state_dir(&repo)
        .expect("the state dir")
        .join("mutate")
        .join("schema")
        .join("reach");
    let sealed: std::collections::BTreeMap<String, String> =
        batten::mutate::schema::sealed_cases(&batten_facts::unit_store::OnDisk, &base)
            .into_iter()
            .map(|record| (record.case.0, record.tested))
            .collect();
    assert_eq!(
        (
            sealed.get("tests::uses_alpha").map(String::as_str),
            sealed.get("tests::uses_beta").map(String::as_str),
        ),
        (Some(PINNED_ALPHA), Some(PINNED_USES)),
        "a use alpha never names moves it not; beta names the new module\n{sealed:?}"
    );
}

/// `uses_beta`'s selection digest over [`SELECTED`] with a `use` of a second
/// module that only it calls, under `tc3`.
const PINNED_USES: &str = "7b63c77f6e5f31d0cd14b053c3543fb9075ab46337f6c4afb1231ba66f35403c";

/// The census is written to the branch's lap record the moment it is taken,
/// where restarts and reseals cannot erase it (#1276, 10 Dec: a census on
/// stderr alone was resealed over before anyone attributed it).
///
/// Fails by: a census on stderr only.
#[test]
fn the_census_reaches_the_lap_record() {
    use batten::mutate::{resume, schema};
    // THE LAP RECORD IS KEYED BY BRANCH, so the fixture is a repository; the
    // census is what `journaled` takes over it, in-process, and the line it
    // says reaches the record through the call `journaled` makes.
    let repo = selected_repo("step-select-census-record");
    let resources = schema::resource_ids(
        &batten_ambient::host::HostEnv::default(),
        &batten::git::WorktreeRoot::at(&repo).expect("the fixture's tree"),
    )
    .expect("the fixture's content ids");
    let judged = resume::held_census_with(
        &batten::loader::config::ParseCache::off(),
        &batten_facts::unit_store::OnDisk,
        &repo,
        &resources,
        "",
        || Ok(resume::case_build_digest_with(&resources, COMPILER)),
    )
    .expect("judge the reach store");
    let err = resume::census_said(Ok(&judged.census));
    resume::record_census(
        &batten::loader::config::ParseCache::off(),
        &repo,
        "suite",
        &err,
    );
    let receipts = repo.join(".git").join("batten-receipts");
    let recorded: String = std::fs::read_dir(&receipts)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("lap."))
        .filter_map(|entry| batten::fsio::stream::source_text(entry.path()).ok())
        .collect();
    assert!(
        recorded
            .lines()
            .any(|line| line.starts_with("census suite selection held 3 of 3 sealed")),
        "{recorded}\n{err}"
    );
}

/// A file a recorded case read at run time, or one its code holds by an
/// include, reruns that case and no other.
///
/// Fails by: a case skipped over a moved fixture it read or a moved file its
/// code includes (a stale pass of a rebuilt constant), or a case rerun over a
/// file it neither read nor holds.
#[test]
fn a_moved_file_a_recorded_case_read_or_includes_reruns_it_alone() {
    let repo = selected_tree("step-select-file");
    let first = keys(&judged(&repo, ""));
    common::write(&repo, "data.txt", "the fixture moved\n");
    let read = judged(&repo, "");
    let moved = keys(&read);
    assert_unrecorded_unheld(&read);
    assert_eq!(
        (&moved[0], &moved[2]),
        (&first[0], &first[2]),
        "a moved runtime fixture reruns no case that did not read it"
    );
    assert_ne!(
        moved[1], first[1],
        "a moved runtime fixture reruns the case that read it"
    );
    common::write(&repo, "tpl.txt", "the template moved\n");
    let included = keys(&judged(&repo, ""));
    assert_ne!(
        included[0], moved[0],
        "a moved include reruns the case whose code holds it"
    );
    assert_eq!(
        included[2], moved[2],
        "a moved include reruns no other case"
    );
}

/// A case the recorder traced keys on its recorded reads, as `test:traced`'s
/// cases do once the row is journaled (CLOUD-2784, kind 1): a byte written
/// to a file no record names reruns none of them.
///
/// Fails by: a traced case rerun over a byte it never read (the row keyed on
/// the whole tree again), or the untraced case held over it.
#[test]
fn a_traced_case_of_the_row_does_not_rerun_on_a_byte_it_did_not_read() {
    let repo = selected_tree("step-select-unread");
    let first = keys(&judged(&repo, ""));
    common::write(&repo, "unread.txt", "no case read this\n");
    let after = judged(&repo, "");
    assert_eq!(
        keys(&after),
        first,
        "an unread byte reruns only the case with no recorded reads"
    );
    assert_unrecorded_unheld(&after);
}

/// A case the row names in `whole_tree` reruns on any byte, though its record
/// says what it read (CLOUD-2784, kind 3); the cases it does not name keep
/// their recorded keys.
///
/// Fails by: the named case held over a byte it never recorded reading (the
/// list unread), or an unnamed traced case rerun with it (the list applied to
/// the whole row).
#[test]
fn the_named_whole_tree_case_reruns_on_any_byte() {
    use batten::mutate::resume;
    let repo = selected_tree("step-select-named");
    let whole_tree = [String::from("uses_beta")];
    let first = judged(&repo, "");
    common::write(&repo, "unread.txt", "no case read this\n");
    let after = judged(&repo, "");
    let expected = resume::expectations(&after.held, &whole_tree);
    let beta = (String::from("tests::uses_beta"), String::from("fix"));
    assert!(
        !expected.contains_key(&beta),
        "the named case reruns: {expected:?}"
    );
    let unnamed: Vec<_> = expected.into_iter().collect();
    let kept: Vec<_> = resume::expectations(&first.held, &whole_tree)
        .into_iter()
        .collect();
    assert_eq!(
        unnamed, kept,
        "the cases it does not name keep their recorded keys"
    );
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_unrecorded_unheld(&after);
}

/// An edit to a workspace package the sweep never probed reruns every
/// recorded case, though no record names a function of it and no name a case
/// reaches leads there: the conservative fold, since a record cannot say which
/// cases run code it never probed.
///
/// Fails by: a recorded case skipped over an edit to a package no record
/// covers (a stale pass reused wherever that code is reached by an edge no
/// name shows), or an unmoved tree rerunning anything.
#[test]
fn an_edit_to_an_unprobed_workspace_package_reruns_a_recorded_case() {
    let repo = selected_tree("step-select-unprobed");
    let first = keys(&judged(&repo, ""));
    assert_eq!(
        keys(&judged(&repo, "")),
        first,
        "an unmoved tree reruns nothing"
    );
    common::write(
        &repo,
        "helper/src/lib.rs",
        &format!("{HELPER}pub fn four() -> u8 {{ 4 }}\n"),
    );
    assert_every_case_reruns(&first, &keys(&judged(&repo, "")));
}

/// The `[[provision]]` row `batten mutate cargo` resolves cargo-mutants by,
/// as the repository's own `batten.toml` pins it: the reach seed lists the
/// workspace with it.
///
/// A FIXTURE RELEASE, NEVER THE NETWORK (18 Dec, AU14): the row's URL is
/// answered in process by the forge [`mutants_release`] returns, with this
/// repository's own provisioned cargo-mutants, packed as the release's `tar_gz`
/// and pinned by its sha256. The download used to reach github.com, and only
/// through the host's proxy, so under a sealed environment every case naming
/// this row read `cargo-mutants runner-absent`, and in a container with no
/// egress it always would. A run reading the row is handed that forge.
pub(crate) const MUTANTS_PROVISION: MutantsProvision = MutantsProvision;

/// [`MUTANTS_PROVISION`]: written as the row, serving its release.
pub(crate) struct MutantsProvision;

impl std::fmt::Display for MutantsProvision {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(mutants_provision())
    }
}

/// Where the fixture release is served: a host no resolver answers.
const MUTANTS_RELEASE: &str = "https://cargo-mutants.fixture.invalid/cargo-mutants-27.1.0.tar.gz";

/// The fixture release's bytes, packed once per process with the row
/// ([`mutants_provision`]): data, never an answerer.
static SERVED: std::sync::OnceLock<std::sync::Arc<Vec<u8>>> = std::sync::OnceLock::new();

/// The forge a run reading [`MUTANTS_PROVISION`] is handed (AU27): it answers
/// the row's URL with the fixture release and declines every other address,
/// so a run handed it reaches the network for nothing else. Never installed
/// for the whole process.
pub(crate) fn mutants_release() -> batten::rest::Fixture {
    let _ = mutants_provision();
    let served = std::sync::Arc::clone(SERVED.get().expect("the release is packed with its row"));
    batten::rest::Fixture::live().with_answering(batten::fetch::Answering::by(Box::new(
        move |calls| {
            calls
                .iter()
                .map(|call| {
                    if call.url == MUTANTS_RELEASE {
                        Ok(batten::fetch::Response {
                            status: 200,
                            body: served.as_ref().clone(),
                            headers: Vec::new(),
                        })
                    } else {
                        Err(anyhow::Error::new(batten::fetch::Declined))
                    }
                })
                .collect()
        },
    )))
}

/// The row, once per process, its release packed for [`mutants_release`].
fn mutants_provision() -> &'static str {
    static ROW: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ROW.get_or_init(|| {
        let root = crate::common::at_root(".");
        // THE ROW'S IDENTITY, NOT THE WHOLE CONFIG: loading `batten.toml` checks
        // the engine pin, so the fixture failed on every tree that had not been
        // re-pinned yet. Where the binary is cached follows from the name and
        // the version alone (`provision::binary_path`).
        let entry: batten::config_model::Provision = toml::from_str(&format!(
            "name = \"cargo-mutants\"\nversion = \"27.1.0\"\nunpack = \"tar_gz\"\n\
             binary = \"cargo-mutants\"\nurl = \"{MUTANTS_RELEASE}\"\nsha256 = \"{}\"\n",
            "0".repeat(64)
        ))
        .expect("the row's identity");
        // THIS REPOSITORY'S OWN STORE, never the case's scratch state:
        // `binary_path` follows the state root in force, which a case points at
        // a scratch directory holding nothing.
        let data = crate::common::developer_data_home().expect("a home");
        let store = batten::state::repo_state_dir_under(&data, &batten::git::state_checkout(&batten_ambient::host::current().unwrap_or_default(), &root))
            .expect("this repository's state directory");
        let binary = batten::provision::entry_dir(&store, &entry)
            .join("bin")
            .join("cargo-mutants");
        assert!(
            binary.is_file(),
            "this repository's cargo-mutants is provisioned: run `batten provision apply`"
        );
        let archive = release_of("cargo-mutants", &binary);
        let sha256 = {
            use sha2::Digest as _;
            sha2::Sha256::digest(&archive)
                .iter()
                .fold(String::new(), |mut hex, byte| {
                    use std::fmt::Write as _;
                    let _ = write!(hex, "{byte:02x}");
                    hex
                })
        };
        let _ = SERVED.set(std::sync::Arc::new(archive));
        let platform = |name: &str| {
            format!("[provision.platforms.{name}]\nurl = \"{MUTANTS_RELEASE}\"\nsha256 = \"{sha256}\"\n\n")
        };
        format!(
            "\n[[provision]]\nname = \"cargo-mutants\"\nversion = \"27.1.0\"\n\
             unpack = \"tar_gz\"\nbinary = \"cargo-mutants\"\n\n{}{}",
            platform("linux-x86_64"),
            platform("linux-aarch64"),
        )
    })
}

/// `binary` packed as a release's `tar_gz`: one executable entry named `name`.
fn release_of(name: &str, binary: &std::path::Path) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(encoder);
    archive
        .append_path_with_name(binary, name)
        .expect("pack the binary");
    archive
        .into_inner()
        .expect("finish the archive")
        .finish()
        .expect("finish the gzip")
}

/// After a sweep, the lap's passes are keyed for the next head and no reach
/// seed starts ([`batten::after_the_sweep`]): each held case whose last run
/// passed over this tree takes a pass, the store being the sweep's own.
///
/// IN PROCESS (CLOUD-2904): the sweep's tail over the plain sealed fixture,
/// its store and a suite run's notes as data ([`batten::after_the_sweep_in`]),
/// against a suite, a sweep and a suite again over a toy crate.
///
/// Fails by: the sweep keying none of the passes the suite left, so the next
/// head reruns each held case to earn it; or a reach seed started to key them.
#[test]
fn after_the_sweep_keys_the_laps_passes_and_starts_no_seed() {
    let (repo, index) = selected_tree_indexed("step-after-sweep");
    let resources = tree_ids(&repo);
    let over = batten::mutate::schema::tree_ids_digest(&resources);
    let state = common::scratch("step-after-sweep-state");
    common::write(&state, "env", "the run's environment");
    for case in ["uses_alpha", "uses_beta", "uses_gamma"] {
        let name = format!("tests::{case}");
        common::write(
            &state.join("ran"),
            &batten::mutate::resume::expect_name(&name, "fix"),
            &format!("{over}\n--exact\x1f{name}\n1500000"),
        );
    }
    let mut out = Vec::new();
    let keyed = batten::after_the_sweep_in(
        &batten::loader::config::ParseCache::off(),
        &batten_facts::unit_store::OnDisk,
        (&repo, &reach_beside(&repo)),
        &[state],
        (&resources, Some(&index)),
        &|| {
            Ok(batten::mutate::resume::case_build_digest_with(
                &resources, COMPILER,
            ))
        },
        &mut out,
    )
    .expect("the sweep's tail");
    assert_eq!(keyed, 3, "{}", String::from_utf8_lossy(&out));
    assert!(
        !reach_beside(&repo).join("seed").exists() && !repo.join(".git").exists(),
        "no seed ran: the lap's sweep is the producer"
    );
}

/// **THE TRACED ROW ANSWERS PER CASE AFTER A KILL** (CLOUD-2784): the committed
/// `test:traced` row journals its nextest run, so the per-case resume that
/// [`a_nextest_step_killed_mid_suite_reruns_only_unfinished_cases`] holds is
/// the row's own: a kill after case `j` of `n` runs `n - j` next.
///
/// Fails by: the row's `journal` line dropped (a kill restarts all its cases).
#[test]
fn the_traced_row_answers_per_case_after_a_kill() {
    let steps = common::committed_steps();
    let journal = steps
        .iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some("test:traced"))
        .and_then(|row| row.get("journal"))
        .and_then(toml::Value::as_str);
    assert_eq!(
        journal,
        Some("nextest"),
        "the traced row keeps a per-case journal"
    );
}
