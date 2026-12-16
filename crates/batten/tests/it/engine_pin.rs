//! The engine pin, read before the parse (CLOUD-2061).
//!
//! Driven through the compiled binary over scratch configs. The source-pin cases
//! run a COPY of the binary in their own scratch directory, so the stamp each
//! writes sits beside that copy alone — a stamp beside the shared test binary
//! would be read by every case running in parallel.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use batten::capture::Streamed as _;

use std::path::{Path, PathBuf};
use std::process::Output;

/// This build's identity as a tag (CLOUD-2903): `v` plus a dev pre-release for
/// every build the suite runs, since no test build is the marked release.
fn this_build() -> String {
    batten::engine::release()
}

fn repo(name: &str, config: &str) -> PathBuf {
    let dir = common::scratch(name);
    common::write(&dir, "batten.toml", config);
    common::init_repo(&dir);
    // An INDEX, which a fresh `git init` lacks and `engine digest` reads.
    common::git_in(&dir, &["add", "batten.toml"]);
    dir
}

fn run(binary: &Path, dir: &Path, args: &[&str]) -> Output {
    run_engine(binary, dir, args, false)
}

#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: the source-pin cases run a private COPY of the compiled binary so its stamp is its own, which `common::batten` cannot target because it names the shared binary"
)]
fn run_engine(binary: &Path, dir: &Path, args: &[&str], local: bool) -> Output {
    let mut command = std::process::Command::new(binary);
    command
        .args(args)
        .current_dir(dir)
        // These cases measure the pre-parse refusal, which is what a stale engine
        // answers once its one update has run; without this the startup update
        // (CLOUD-2062) would download or build before the refusal is reached.
        // The guard NAMES the engine followed to (9 Dec): naming this binary
        // is what makes it decide as itself.
        .env("BATTEN_ENGINE_UPDATED", binary)
        // ENFORCEMENT IS THE SUBJECT, so the suite's `BATTEN_ENGINE=local`
        // (CLOUD-2232) is not inherited; a case that wants it asks for it.
        .env_remove(batten::engine::LOCAL_ENV);
    if local {
        command.env(batten::engine::LOCAL_ENV, "local");
    }
    // A just-copied binary can be briefly unexecutable (ETXTBSY) while a sibling
    // case's fork holds its write handle; see `common::spawn_copy`.
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    common::finished(common::spawn_copy(&mut command)).expect("run batten")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A private copy of the binary, so its stamp is its own.
fn private_binary(dir: &Path) -> PathBuf {
    let copy = dir.join("bin").join("batten");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(common::batten_exe(), &copy).unwrap();
    copy
}

fn shared() -> PathBuf {
    PathBuf::from(common::batten_exe())
}

#[test]
fn a_release_pin_naming_this_build_loads() {
    let release = this_build();
    let dir = repo(
        "engine-pin-release-same",
        &format!("version = 1\nengine = {{ release = \"{release}\" }}\n"),
    );
    let output = run(&shared(), &dir, &["config", "show"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn a_release_pin_naming_another_build_is_refused_with_its_install() {
    let dir = repo(
        "engine-pin-release-other",
        "version = 1\nengine = { release = \"v0.0.1\" }\n",
    );
    let output = run(&shared(), &dir, &["config", "show"]);
    let said = text(&output);
    assert!(
        !output.status.success(),
        "a stale engine must not load: {said}"
    );
    // THE ENGINE'S OWN VERB, never a consumer installer (CLOUD-2116): it is the one
    // command the hook's floor admits over this same skew, so it is the only
    // remedy a refused session can actually run.
    assert!(
        said.contains("v0.0.1") && said.contains("`batten engine install`"),
        "the refusal names the pin and the install: {said}"
    );
    assert!(
        !said.contains("install.sh"),
        "an installer the floor refuses is not a remedy: {said}"
    );
}

#[test]
fn a_source_pin_matching_the_stamp_loads() {
    let dir = repo("engine-pin-source-same", "version = 1\n");
    // An engine input, so the digest names a source rather than nothing
    // (CLOUD-2230).
    common::write(&dir, "crates/engine/src/lib.rs", "// the engine\n");
    common::git_in(&dir, &["add", "crates"]);
    let binary = private_binary(&dir);
    let digest = text(&run(&binary, &dir, &["engine", "digest"]))
        .trim()
        .to_owned();
    assert_eq!(digest.len(), 64, "a digest is 64 hex: {digest}");
    // `engine stamp` REFUSES here (CLOUD-2903): this binary was built from
    // batten's tree, not the fixture's, so it cannot attest the fixture. The
    // stamp this case loads under is written as the install writes it.
    let refused = run(&binary, &dir, &["engine", "stamp"]);
    assert!(!refused.status.success(), "{}", text(&refused));
    assert!(
        text(&refused).contains("built from source"),
        "{}",
        text(&refused)
    );
    batten::engine::stamp(&binary, &digest).unwrap();
    common::write(
        &dir,
        "batten.toml",
        &format!("version = 1\nengine = {{ source = \"{digest}\" }}\n"),
    );
    let output = run(&binary, &dir, &["config", "show"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn a_stamp_over_no_inputs_is_refused() {
    // CLOUD-2230. A tree tracking no engine input hashes to SHA-256's empty
    // value, which names no source; measured on #1132 a debug binary carried
    // that stamp and every `cargo run -p batten` task refused under a source pin.
    let dir = repo("engine-pin-stamp-empty", "version = 1\n");
    let binary = private_binary(&dir);
    let stamped = run(&binary, &dir, &["engine", "stamp"]);
    assert!(!stamped.status.success(), "{}", text(&stamped));
    assert!(
        text(&stamped).contains("no engine input"),
        "{}",
        text(&stamped)
    );
    assert!(
        !batten::engine::stamp_path(&binary).exists(),
        "nothing is written over no inputs"
    );
}

/// `BATTEN_ENGINE=local` RUNS THIS BINARY AS IT IS (CLOUD-2232), Go's
/// `GOTOOLCHAIN=local`: the same unstamped installed engine the case below
/// refuses loads under it. A release pin it does not name is still refused,
/// so the variable is no general bypass.
#[test]
fn the_local_engine_runs_under_a_source_pin() {
    let dir = repo(
        "engine-pin-source-local",
        &format!(
            "version = 1\nengine = {{ source = \"{}\" }}\n",
            "0".repeat(64)
        ),
    );
    let installed = common::scratch("engine-pin-source-local-installed");
    let binary = private_binary(&installed);
    let output = run_engine(&binary, &dir, &["config", "show"], true);
    assert!(output.status.success(), "{}", text(&output));

    common::write(
        &dir,
        "batten.toml",
        "version = 1\nengine = { release = \"v9.9.9\" }\n",
    );
    let output = run_engine(&binary, &dir, &["config", "show"], true);
    assert!(
        !output.status.success(),
        "a release pin is enforced under `local` too: {}",
        text(&output)
    );
}

#[test]
fn a_source_pin_without_a_stamp_is_refused() {
    let digest = "0".repeat(64);
    let dir = repo(
        "engine-pin-source-unstamped",
        &format!("version = 1\nengine = {{ source = \"{digest}\" }}\n"),
    );
    // AN INSTALLED ENGINE, OUTSIDE THE CHECKOUT. A build inside it is refused
    // the same way since 9 Dec (`a_tree_build_follows_a_source_pin_to_its_stamped_engine`).
    let installed = common::scratch("engine-pin-source-unstamped-installed");
    let binary = private_binary(&installed);
    let output = run(&binary, &dir, &["config", "show"]);
    let said = text(&output);
    assert!(
        !output.status.success(),
        "an unstamped engine must not load: {said}"
    );
    assert!(
        said.contains("`batten engine install`"),
        "the refusal names the build: {said}"
    );
}

// ---------------------------------------------------------------------------
// 9 Dec: WHICHEVER `batten` RUNS, THE PINNED ONE DECIDES. Each case runs real
// copies of the binary — an unstamped tree build first on PATH, a copy stamped
// with the pin installed outside the tree — and reads which one decided from
// whether `config show` loads: only the stamped engine passes the pre-parse
// refusal, so a load means the follow reached it, a refusal that it did not.
// ---------------------------------------------------------------------------

/// The pin every case below writes: a digest no real build carries.
const PIN: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// A checkout pinning [`PIN`], an unstamped build at its `target/release`, and
/// a copy stamped with the pin installed outside it: `(checkout, tree build,
/// installed dir)`.
fn pinned_checkout(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = repo(
        name,
        &format!("version = 1\nengine = {{ source = \"{PIN}\" }}\n"),
    );
    let tree = dir.join("target").join("release").join("batten");
    std::fs::create_dir_all(tree.parent().unwrap()).unwrap();
    std::fs::copy(common::batten_exe(), &tree).unwrap();
    let installed = common::scratch(&format!("{name}-installed"));
    batten::engine::stamp(&private_binary(&installed), PIN).unwrap();
    (dir, tree, installed.join("bin"))
}

/// `binary <args>` in `dir`, the follow armed, `path` first on PATH, `guard`
/// as `BATTEN_ENGINE_UPDATED` when given.
#[expect(
    clippy::disallowed_types,
    reason = "stays: the case runs private COPIES of the binary, which `common::batten` cannot target"
)]
fn run_on_path(
    binary: &Path,
    dir: &Path,
    args: &[&str],
    path: &[&Path],
    guard: Option<&Path>,
) -> Output {
    let inherited = std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default());
    let joined = std::env::join_paths(
        path.iter()
            .map(|dir| dir.to_path_buf())
            .chain(std::env::split_paths(&inherited)),
    )
    .unwrap();
    let mut command = std::process::Command::new(binary);
    command
        .args(args)
        .current_dir(dir)
        .env("PATH", joined)
        .env_remove("BATTEN_ENGINE_UPDATED")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove(batten::engine::LOCAL_ENV)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(guard) = guard {
        command.env("BATTEN_ENGINE_UPDATED", guard);
    }
    common::finished(common::spawn_copy(&mut command)).expect("run batten")
}

/// Fails by: a build inside the checkout exempt from the follow (CLOUD-2063's
/// arm), or admitted by the pre-parse floor as "the tree's own build" — either
/// way an unpinned engine decides. Under `mise` that build is first on PATH.
#[test]
fn a_tree_build_follows_a_source_pin_to_its_stamped_engine() {
    let (dir, tree, installed) = pinned_checkout("engine-pin-tree-follows");
    let alone = run_on_path(&tree, &dir, &["config", "show"], &[], None);
    assert!(
        !alone.status.success() && text(&alone).contains("`batten engine install`"),
        "with no stamped engine the tree build refuses, naming the install: {}",
        text(&alone)
    );
    let followed = run_on_path(&tree, &dir, &["config", "show"], &[&installed], None);
    assert!(followed.status.success(), "{}", text(&followed));
    let path = run_on_path(&tree, &dir, &["engine", "path"], &[&installed], None);
    assert!(path.status.success(), "{}", text(&path));
    assert_eq!(
        Path::new(String::from_utf8_lossy(&path.stdout).trim()),
        installed.join("batten"),
        "`engine path` names the stamped engine, whichever binary answers"
    );
}

/// Fails by: the follow trusting the tree's build because it is the tree's
/// (followed whatever it held), so a build stamped with ANOTHER digest
/// decides as the pin.
#[test]
fn a_build_stamped_with_another_digest_is_not_the_pinned_engine() {
    let (dir, tree, installed) = pinned_checkout("engine-pin-other-stamp");
    batten::engine::stamp(&tree, &"2".repeat(64)).unwrap();
    let refused = run_on_path(&tree, &dir, &["config", "show"], &[], None);
    assert!(!refused.status.success(), "{}", text(&refused));
    assert!(
        text(&refused).contains(PIN),
        "the refusal names the pin: {}",
        text(&refused)
    );
    let path = run_on_path(&tree, &dir, &["engine", "path"], &[], None);
    assert!(!path.status.success(), "{}", text(&path));
    let followed = run_on_path(&tree, &dir, &["config", "show"], &[&installed], None);
    assert!(followed.status.success(), "{}", text(&followed));
}

/// Fails by: the follow guard spared EVERY process that inherits it (it was
/// `1`), so a `batten` the pinned engine's own child resolved from PATH — the
/// lap step's — decided as the unstamped build first on PATH.
#[test]
fn a_descendant_of_the_pinned_engine_that_is_not_it_still_follows() {
    let (dir, tree, installed) = pinned_checkout("engine-pin-descendant");
    let tree_dir = tree.parent().unwrap().to_path_buf();
    // The tree build follows to the stamped engine, which runs `exec`; its
    // child resolves `batten` from PATH — the tree build again — with the
    // guard inherited, and must follow again rather than decide. Through
    // `env`, as a step's own process resolves it: `exec` given `batten`
    // directly resolves it itself, to the running engine, and never reaches
    // the tree build (measured: the case then passed under `guard-a-flag`).
    let nested = run_on_path(
        &tree,
        &dir,
        &["exec", "--", "env", "batten", "config", "show"],
        &[&tree_dir, &installed],
        None,
    );
    assert!(nested.status.success(), "{}", text(&nested));
}

/// Fails by: the guard read as a flag, not an identity — any value spares
/// any binary (the descendant hole), or no value spares the followed engine
/// (a follow loop).
#[test]
fn only_the_engine_the_guard_names_is_spared_the_follow() {
    let (dir, tree, installed) = pinned_checkout("engine-pin-guard");
    let other = run_on_path(
        &tree,
        &dir,
        &["config", "show"],
        &[&installed],
        Some(&installed.join("batten")),
    );
    assert!(
        other.status.success(),
        "a guard naming another engine follows: {}",
        text(&other)
    );
    let itself = run_on_path(&tree, &dir, &["config", "show"], &[&installed], Some(&tree));
    assert!(
        !itself.status.success(),
        "a guard naming this binary decides as itself, and it is unstamped: {}",
        text(&itself)
    );
}

#[test]
fn a_config_without_a_pin_loads() {
    let dir = repo("engine-pin-none", "version = 1\n");
    let output = run(&shared(), &dir, &["config", "show"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn a_pin_naming_both_or_neither_is_refused() {
    for (name, pin) in [
        (
            "engine-pin-both",
            "{ release = \"v0.0.1\", source = \"00\" }",
        ),
        ("engine-pin-neither", "{}"),
    ] {
        let dir = repo(name, &format!("version = 1\nengine = {pin}\n"));
        let output = run(&shared(), &dir, &["config", "show"]);
        assert!(!output.status.success(), "{pin}: {}", text(&output));
    }
}

#[test]
fn the_digest_moves_when_a_tracked_engine_file_changes_and_not_for_an_untracked_one() {
    let dir = repo("engine-pin-digest", "version = 1\n");
    common::write(&dir, "crates/x/src/lib.rs", "fn a() {}\n");
    common::git_in(&dir, &["add", "crates/x/src/lib.rs"]);
    let digest = |dir: &Path| text(&run(&shared(), dir, &["engine", "digest"]));
    let before = digest(&dir);
    common::write(&dir, "crates/x/src/scratch.rs", "untracked\n");
    assert_eq!(
        digest(&dir),
        before,
        "an untracked file is not an engine input"
    );
    common::write(&dir, "crates/x/src/lib.rs", "fn b() {}\n");
    assert_ne!(digest(&dir), before, "a tracked engine input changed");
}

#[test]
fn a_local_override_cannot_set_the_pin() {
    let release = this_build();
    let dir = repo("engine-pin-local", "version = 1\n");
    common::write(
        &dir,
        "batten.local.toml",
        &format!("version = 1\nengine = {{ release = \"{release}\" }}\n"),
    );
    let output = run(&shared(), &dir, &["config", "show"]);
    let said = text(&output);
    assert!(!output.status.success(), "{said}");
    assert!(
        said.contains("`engine`"),
        "the refusal names the key: {said}"
    );
}

// ---------------------------------------------------------------------------
// CLOUD-2595: the pin is followed before the parse and written into a config
// that pins nothing, as the `engine` key at the head of the file.
//
// The follow and write cases need a served release, so they reuse the install
// suite's loopback TLS host rather than a fourth copy of it (CLOUD-2431). Its
// release ships a shell script, so a followed engine is observed by its output.
// They are Linux-only, as the install suite's are: the fixture archive is a tar
// of a `#!/bin/sh` script.
// ---------------------------------------------------------------------------

use crate::engine_install::{WANTED, release_host, served_env};

/// What the fixture release's binary prints when a follow runs it.
const FIXTURE_SAYS: &str = "the fixture release";

/// The release `config` pins, read as the engine reads it.
fn pinned(config: &str) -> Option<String> {
    batten::engine::declared(config)?.release
}

/// `batten <args>` in `dir` with the follow armed: no `BATTEN_ENGINE_UPDATED`,
/// state inside the case, neither `CI` nor the local-engine override ambient,
/// `stdin` on a pipe when given.
fn following(dir: &Path, args: &[&str], env: &[(&str, &str)], stdin: Option<&str>) -> Output {
    use common::StateHome as _;
    use std::io::Write as _;
    let mut command = common::batten();
    command
        .state_dir(&dir.join("data"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env_remove("CI")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env_remove("BATTEN_ENGINE_UPDATED")
        .env_remove(batten::engine::LOCAL_ENV)
        .env_remove("BATTEN_RELEASES")
        .env_remove("BATTEN_VERSION_FROM_REF")
        .env_remove("BATTEN_VERSION")
        .env_remove("BATTEN_INSTALL_DIR")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().expect("spawn batten");
    let mut pipe = child.stdin.take().expect("piped stdin");
    if let Some(input) = stdin {
        pipe.write_all(input.as_bytes()).expect("write stdin");
    }
    drop(pipe);
    crate::common::finished(child).expect("run batten")
}

/// `engine install` into a directory of the case's own, as the bootstrap's last
/// step runs it.
fn installing(dir: &Path, env: &[(&str, &str)]) -> Output {
    let named = dir.join("bin");
    let named = named.display().to_string();
    let mut env = env.to_vec();
    env.push(("BATTEN_INSTALL_DIR", named.as_str()));
    env.push(("BATTEN_ALLOW_OFF_PATH", "1"));
    following(dir, &["engine", "install"], &env, None)
}

/// A config this build refuses at load, whatever else it says.
const REFUSED_HERE: &str = "version = 1\nnot_a_key = true\n";

#[test]
fn a_pin_over_a_file_this_build_refuses_is_followed_before_the_parse() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-followed-unparsed");
    let (_host, served) = release_host(&dir, WANTED, WANTED);
    // A file THIS build refuses, so only a pin read before the parse can get
    // the call judged — and a `[[provision]] batten` row, which pins nothing,
    // never stands in for the key (CLOUD-2595's row pin is retired).
    common::write(
        &dir,
        "batten.toml",
        &format!(
            "version = 1\nengine = {{ release = \"{WANTED}\" }}\nnot_a_key = true\n\n\
             [[provision]]\nname = \"batten\"\nversion = \"0.0.1\"\n"
        ),
    );
    let output = following(&dir, &["config", "show"], &served_env(&served), None);
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(FIXTURE_SAYS),
        "the pinned release ran instead of this build: {}",
        text(&output)
    );
    assert!(output.status.success(), "{}", text(&output));
}

/// EVERY INVOCATION IS ANSWERED BY THE PINNED ENGINE, never the stale build
/// (CLOUD-2840): the follow happens at the binary's one entry, before argv is
/// parsed, so no shape of argv — one this build refuses, one it answers itself
/// (`--help`, `--version`, a bare call), a verb, a hook call — is decided
/// here first. The `engine` verbs are not in the list: they are the pin's own
/// surface and run as the build they are.
///
/// Fails by: any path that reaches the parse, or decides anything, under a
/// stale release pin without having followed. Measured on a fresh container:
/// the PATH release refused `startup --session` ("unexpected argument") before
/// any follow, and the install gate held the session forever.
#[test]
fn every_invocation_shape_is_answered_by_the_pinned_engine() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-every-shape");
    let (_host, served) = release_host(&dir, WANTED, WANTED);
    common::write(
        &dir,
        "batten.toml",
        &format!("version = 1\nengine = {{ release = \"{WANTED}\" }}\n"),
    );
    let payload = batten_facts::json::json!({
        "session_id": "cloud-2840-every-shape",
        "transcript_path": "/dev/null",
        "cwd": dir.display().to_string(),
        "permission_mode": "default",
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "ls" },
    })
    .to_string();
    let hook = Some(payload.as_str());
    let shapes: &[(&[&str], Option<&str>)] = &[
        (&["--version"], None),
        (&["--help"], None),
        (&["startup", "--help"], None),
        (&[], None),
        (&["startup", "--session"], None),
        (&["startup", "--no-such-flag"], None),
        (&["no-such-verb"], None),
        (&["config", "show"], None),
        (&["adjudicate", "--harness", "claude-code"], hook),
        (
            &["adjudicate", "--harness", "claude-code", "--no-such-flag"],
            hook,
        ),
    ];
    for (args, stdin) in shapes {
        let output = following(&dir, args, &served_env(&served), *stdin);
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(FIXTURE_SAYS),
            "`batten {}` was answered by the stale build, not the pinned engine: {}",
            args.join(" "),
            text(&output)
        );
    }
}

/// A scratch repo whose `batten.toml` pins the served fixture release, which
/// this build is not.
fn pinned_to_the_fixture(name: &str) -> (PathBuf, impl Sized, Vec<(String, String)>) {
    let dir = common::scratch_repo(name);
    let (host, served) = release_host(&dir, WANTED, WANTED);
    common::write(
        &dir,
        "batten.toml",
        &format!("version = 1\nengine = {{ release = \"{WANTED}\" }}\n"),
    );
    (dir, host, served)
}

/// `artifacts write` DESCRIBES THE RUNNING ENGINE, NOT THE PIN (CLOUD-2985):
/// handed to the pin, a branch that adds a config field writes the pinned
/// engine's schema instead of its own.
///
/// Fails by: deleting `"artifacts"` from `SELF_DESCRIBING_VERBS` — the fixture
/// release answers and no schema is written.
#[test]
fn artifacts_write_describes_the_running_engine_not_the_pin() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, _host, env) = pinned_to_the_fixture("engine-pin-artifacts-own");
    let env = served_env(&env);
    let output = following(
        &dir,
        &["artifacts", "write", "--schema", "schema"],
        &env,
        None,
    );
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains(FIXTURE_SAYS),
        "the pinned release answered: {}",
        text(&output)
    );
    let written = std::fs::read_to_string(dir.join("schema/batten.schema.json"))
        .expect("the running engine wrote its schema");
    let derived = batten::loader::config::schema().expect("schema derives");
    assert_eq!(written, format!("{derived}\n"));
}

/// `generate schema` DESCRIBES THE RUNNING ENGINE, NOT THE PIN (CLOUD-2985):
/// the drift check compares the committed schema against this verb.
///
/// Fails by: deleting `"generate"` from `SELF_DESCRIBING_VERBS` — the fixture
/// release answers.
#[test]
fn generate_schema_describes_the_running_engine_not_the_pin() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, _host, env) = pinned_to_the_fixture("engine-pin-generate-own");
    let env = served_env(&env);
    let output = following(&dir, &["generate", "schema"], &env, None);
    assert!(output.status.success(), "{}", text(&output));
    let derived = batten::loader::config::schema().expect("schema derives");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{derived}\n")
    );
}

#[test]
fn a_config_without_a_pin_gains_one_after_a_clean_load() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-written");
    let (_host, served) = release_host(&dir, &release, &release);
    common::write(&dir, "batten.toml", "version = 1\n");
    let output = installing(&dir, &served_env(&served));
    assert!(output.status.success(), "{}", text(&output));
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    // A DEV BUILD NEVER PINS ITSELF (CLOUD-2906): every test build is a dev
    // pre-release, published and answering, and still writes nothing. The
    // release half is `lib.rs`'s `only_a_release_build_adopts_its_own_pin`.
    assert_eq!(pinned(&config), None, "{config}");
    assert!(
        !text(&output).contains("(pinned "),
        "nothing is reported written: {}",
        text(&output)
    );
}

/// Fails by: the hook writing the pin itself, which runs the adoption inline at
/// `SessionStart` (CLOUD-2840 moved it into the setup task), or the dispatched
/// task not writing it.
#[test]
fn the_setup_task_writes_the_pin_and_the_hook_does_not() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-session");
    let (_host, served) = release_host(&dir, &release, &release);
    common::write(&dir, "batten.toml", "version = 1\n");
    let payload = batten_facts::json::json!({
        "session_id": "cloud-2595-start",
        "transcript_path": "/dev/null",
        "cwd": dir.display().to_string(),
        "hook_event_name": "SessionStart",
        "source": "startup",
    })
    .to_string();
    let hook = following(
        &dir,
        &["adjudicate", "--harness", "claude-code"],
        &served_env(&served),
        Some(&payload),
    );
    // THE SETUP TASK WRITES IT, NEVER THE HOOK (CLOUD-2840): `SessionStart`
    // does in-process work only and advises the dispatch, and the task the
    // agent dispatches adopts the engine key.
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    assert_eq!(
        pinned(&config),
        None,
        "the hook writes no pin: {config} {}",
        text(&hook)
    );
    let output = following(&dir, &["startup", "--session"], &served_env(&served), None);
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    // A dev build never pins itself at a session start either (CLOUD-2906).
    assert_eq!(pinned(&config), None, "{config} {}", text(&output));
}

/// Under `--config-in` another directory's file is the authority, so a clean
/// load there says nothing about this file: it is never written.
#[test]
fn a_session_under_config_in_never_writes_the_pin() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-config-in");
    let (_host, served) = release_host(&dir, &release, &release);
    common::write(&dir, "batten.toml", "version = 1\n");
    let elsewhere = dir.join("elsewhere");
    common::write(&elsewhere, "batten.toml", "version = 1\n");
    let payload = batten_facts::json::json!({
        "session_id": "cloud-2595-config-in",
        "transcript_path": "/dev/null",
        "cwd": dir.display().to_string(),
        "hook_event_name": "SessionStart",
        "source": "startup",
    })
    .to_string();
    let elsewhere = elsewhere.display().to_string();
    let mut env = served_env(&served);
    env.push(("BATTEN_CONFIG_IN", elsewhere.as_str()));
    let output = following(
        &dir,
        &["adjudicate", "--harness", "claude-code"],
        &env,
        Some(&payload),
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("batten.toml")).unwrap(),
        "version = 1\n",
        "{}",
        text(&output)
    );
    // The hook adopts nothing at all (CLOUD-2840); the setup task is the
    // writer, so the override is asserted where the write would happen.
    let task = following(&dir, &["startup", "--session"], &env, None);
    assert_eq!(
        std::fs::read_to_string(dir.join("batten.toml")).unwrap(),
        "version = 1\n",
        "the setup task under --config-in: {}",
        text(&task)
    );
}

#[test]
fn a_config_that_fails_to_load_is_never_written() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-unloaded");
    let (_host, served) = release_host(&dir, &release, &release);
    common::write(&dir, "batten.toml", REFUSED_HERE);
    let _ = installing(&dir, &served_env(&served));
    assert_eq!(
        std::fs::read_to_string(dir.join("batten.toml")).unwrap(),
        REFUSED_HERE,
        "a file this engine refuses is not one it pins"
    );
}

#[test]
fn the_written_pin_preserves_every_other_byte() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-bytes");
    let (_host, served) = release_host(&dir, &release, &release);
    let original = "# the consumer's own words\nversion   =   1\n\n# trailing comment, no newline";
    common::write(&dir, "batten.toml", original);
    let output = installing(&dir, &served_env(&served));
    assert!(output.status.success(), "{}", text(&output));
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    // A dev build writes no pin (CLOUD-2906), so every byte is the file's own.
    // Where a pin goes is `engine::adopted`'s own cases.
    assert_eq!(config, original, "{release} writes no byte");
}

#[test]
fn init_writes_the_pin() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-init");
    let (_host, served) = release_host(&dir, &release, &release);
    let _ = std::fs::remove_file(dir.join("batten.toml"));
    let output = following(&dir, &["init"], &served_env(&served), None);
    assert!(output.status.success(), "{}", text(&output));
    let config = std::fs::read_to_string(dir.join("batten.toml")).unwrap();
    // `init` under a dev build writes the config and no pin (CLOUD-2906).
    assert_eq!(pinned(&config), None, "{config}");
    assert!(
        !text(&output).contains("(pinned "),
        "init reports no pin: {}",
        text(&output)
    );
}

/// An install that placed ANOTHER release never writes the running engine's:
/// the pin would name bytes nobody installed.
#[test]
fn an_install_of_a_named_version_writes_no_pin() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    // THE RUNNING ENGINE'S OWN RELEASE IS SERVED, sums and all, so the only
    // thing keeping its pin out of the file is that a NAMED version installed.
    let dir = common::scratch_repo("engine-pin-key-named");
    let (_host, served) = release_host(&dir, &release, &release);
    common::write(&dir, "batten.toml", "version = 1\n");
    let mut env = served_env(&served);
    env.push(("BATTEN_VERSION", &release));
    let output = installing(&dir, &env);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        std::fs::read_to_string(dir.join("batten.toml")).unwrap(),
        "version = 1\n",
        "{}",
        text(&output)
    );
}

/// A checkout CI builds is never dirtied by the write.
#[test]
fn ci_never_writes_the_pin() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-ci");
    let (_host, served) = release_host(&dir, &release, &release);
    common::write(&dir, "batten.toml", "version = 1\n");
    let mut env = served_env(&served);
    env.push(("CI", "true"));
    let output = installing(&dir, &env);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        std::fs::read_to_string(dir.join("batten.toml")).unwrap(),
        "version = 1\n",
        "{}",
        text(&output)
    );
}

#[test]
fn a_followed_pin_names_itself_once() {
    let release = this_build();
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch_repo("engine-pin-key-says-once");
    let (_host, served) = release_host(&dir, WANTED, WANTED);
    common::write(
        &dir,
        "batten.toml",
        &format!("version = 1\nengine = {{ release = \"{WANTED}\" }}\n"),
    );
    let payload = batten_facts::json::json!({
        "session_id": "cloud-2595-named",
        "transcript_path": "/dev/null",
        "cwd": dir.display().to_string(),
        "permission_mode": "default",
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "ls" },
    })
    .to_string();
    let line = format!("batten: this binary is {release}; following the pinned {WANTED}");
    let args = ["adjudicate", "--harness", "claude-code"];
    let first = following(&dir, &args, &served_env(&served), Some(&payload));
    assert!(
        String::from_utf8_lossy(&first.stderr).contains(&line),
        "the first follow of a session names both engines: {}",
        text(&first)
    );
    let second = following(&dir, &args, &served_env(&served), Some(&payload));
    assert!(
        !String::from_utf8_lossy(&second.stderr).contains(&line),
        "and the session hears it once: {}",
        text(&second)
    );
}

/// Fails by: `--require-source` passing a release pin, which sends the tree
/// build a release-pinned session should never run (CLOUD-2840). The refusal is
/// a verdict (`2`), names the one route to a release, and writes nothing.
#[test]
fn require_source_refuses_a_release_pin_and_names_the_install() {
    let release = this_build();
    let config = format!("version = 1\nengine = {{ release = \"{release}\" }}\n");
    let dir = repo("engine-pin-require-source-release", &config);
    let output = run(&shared(), &dir, &["engine", "pin", "--require-source"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("batten engine install"),
        "the refusal names the install: {}",
        text(&output)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("batten.toml")).unwrap(),
        config,
        "the guard writes nothing"
    );
}

/// Fails by: `--require-source` refusing the cases a tree build is right for —
/// a source pin, or no pin at all.
#[test]
fn require_source_admits_a_source_pin_and_no_pin() {
    let source = repo(
        "engine-pin-require-source-source",
        "version = 1\nengine = { source = \"0000\" }\n",
    );
    let output = run(&shared(), &source, &["engine", "pin", "--require-source"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let unpinned = repo("engine-pin-require-source-none", "version = 1\n");
    let output = run(&shared(), &unpinned, &["engine", "pin", "--require-source"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

/// THE TREE'S OWN BUILD ANSWERS THE RELEASE ITS PACKAGE NAMES, AND A COPY
/// OUTSIDE IT DOES NOT (CLOUD-2903). The private copy sits inside the fixture's
/// tree, so it is that tree's build; the shared binary sits outside, so it is
/// judged by its identity, a dev pre-release, which is not the release. Before
/// this row the shared binary loaded here, because every build reported the
/// package version.
#[test]
fn a_checkout_build_answers_its_own_release_pin_and_a_copy_outside_does_not() {
    let declared = batten::engine::declared_release();
    let dir = repo(
        "engine-pin-own-release",
        &format!("version = 1\nengine = {{ release = \"{declared}\" }}\n"),
    );
    let private = private_binary(&dir);
    let inside = run(&private, &dir, &["config", "show"]);
    assert!(inside.status.success(), "{}", text(&inside));

    let outside = run(&shared(), &dir, &["config", "show"]);
    let said = text(&outside);
    assert!(!outside.status.success(), "{said}");
    assert!(
        said.contains(&declared) && said.contains(batten::loader::config::VERSION),
        "the refusal names the pin and this build's identity: {said}"
    );
    let local = run_engine(&shared(), &dir, &["config", "show"], true);
    assert!(local.status.success(), "{}", text(&local));

    common::write(
        &dir,
        "batten.toml",
        "version = 1\nengine = { release = \"v0.0.1\" }\n",
    );
    let other = run(&private, &dir, &["config", "show"]);
    assert!(!other.status.success(), "{}", text(&other));
    assert!(
        text(&other).contains(batten::engine::REPAIR_PINNED),
        "{}",
        text(&other)
    );
}

/// THE VERSION IS THE IDENTITY OF THE TREE IT WAS BUILT FROM (CLOUD-2903):
/// `batten --version` is a dev pre-release of the next patch, and it equals the
/// identity rendered from facts this case gathers ITSELF — the line from its
/// environment and git, HEAD's committer second, and `engine digest`'s fold over
/// the workspace — so it discriminates `build.rs`'s own gathering and shows the
/// build's digest is `engine stamp`'s. Before this row it was `batten 0.0.220`.
#[test]
fn the_version_is_the_identity_of_the_tree_it_was_built_from() {
    use batten::build_identity as identity;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let output = run_engine(&shared(), &root, &["--version"], true);
    assert!(output.status.success(), "{}", text(&output));
    let printed = String::from_utf8(output.stdout).unwrap();

    let reading = |args: &[&str]| -> Option<String> {
        let out = common::git_command(&root, args)
            .streamed_output()
            .expect("run git");
        let said = String::from_utf8(out.stdout).ok()?.trim().to_owned();
        (out.status.success() && !said.is_empty()).then_some(said)
    };
    let branch = reading(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let facts = identity::Facts {
        package: String::from(env!("CARGO_PKG_VERSION")),
        marker: None,
        line: Some(
            identity::line(
                batten_ambient::host::var(identity::BUILD_PR).as_deref(),
                batten_ambient::host::var("GITHUB_REF").as_deref(),
                branch.as_deref(),
            )
            .unwrap(),
        ),
        committed: reading(&["show", "-s", "--format=%ct", "HEAD"]).map(|ct| ct.parse().unwrap()),
        digest: batten::engine::digest(&root)
            .ok()
            .map(|digest| digest[..identity::DIGEST_HEX].to_owned()),
    };
    assert_eq!(
        printed,
        format!("batten {}\n", identity::identity(&facts).unwrap())
    );

    let version = semver::Version::parse(printed.trim().trim_start_matches("batten ")).unwrap();
    let package = semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    assert!(
        version.pre.as_str().starts_with("dev."),
        "an unmarked build is a dev pre-release: {printed}"
    );
    assert_eq!(
        version.cmp_precedence(&package),
        std::cmp::Ordering::Greater,
        "it ranks above the release it follows: {printed}"
    );
    assert_eq!(
        (version.major, version.minor, version.patch),
        (package.major, package.minor, package.patch + 1),
        "it is a pre-release of the next patch: {printed}"
    );
}

/// THE PARITY THE BUILD'S FOLD OWES `engine stamp` (CLOUD-2903): one digest,
/// held by this case rather than by a shared function, so `engine` names
/// nothing new.
#[test]
fn the_build_fold_is_engine_stamps_digest() {
    let dir = repo("engine-pin-build-fold", "version = 1\n");
    let files: [(&str, &str); 3] = [
        ("Cargo.toml", "a"),
        ("crates/x.rs", "b"),
        ("README.md", "c"),
    ];
    let mut inputs = std::collections::BTreeMap::new();
    for (path, body) in files {
        common::write(&dir, path, body);
        common::git_in(&dir, &["add", path]);
        inputs.insert(path.to_owned(), body.as_bytes().to_vec());
    }
    inputs.insert(String::from("batten.toml"), b"version = 1\n".to_vec());
    assert_eq!(
        Some(batten::engine::digest(&dir).unwrap()),
        batten::build_identity::source_digest(&inputs)
    );
}

/// `engine path` PRINTS THE PIN'S CACHED BINARY (CLOUD-2983), fetching it on a
/// miss: the one writer of the cache a `batten-pin` step launches from.
///
/// Fails by: the `path` sub-verb absent — the parse refuses.
#[test]
fn engine_path_prints_the_cached_pinned_release() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, _host, env) = pinned_to_the_fixture("engine-pin-path");
    let env = served_env(&env);
    let output = following(&dir, &["engine", "path"], &env, None);
    assert!(output.status.success(), "{}", text(&output));
    let printed = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let path = PathBuf::from(&printed);
    assert!(path.is_file(), "{}", text(&output));
    assert!(
        path.ends_with(format!("engine/{WANTED}/batten")),
        "{printed}"
    );
    #[expect(
        clippy::disallowed_types,
        reason = "stays, test-only: runs the cached fixture release to show it is the pin"
    )]
    let ran = std::process::Command::new(&path)
        .streamed_output()
        .expect("run the cached pin");
    assert!(String::from_utf8_lossy(&ran.stdout).contains(FIXTURE_SAYS));
}
