//! `batten dist` over the compiled binary — the release build and archive,
//! ported off `mise-tasks/dist.sh` under CLOUD-843.
//!
//! # What the module's own cases cannot show
//!
//! `dist::{archive_stem, archive_ext, is_windows_target, BuildTool, package}` are
//! pure and their unit cases pin the naming contract, the wrapper choice and the
//! one-binary rule. None of them can show that the VERB asks `cargo metadata`
//! from where it stands, refuses an unknown builder before anything runs, runs the
//! build the tool names, finds the binary under the target directory the
//! workspace declares, archives it, and prints two pointers and nothing else.
//! Those are properties of the compiled binary, and they are asserted here over
//! a STUB `cargo` (and `cross`) first on `PATH`: a real cross-build needs the
//! target toolchain and minutes, and the first release is its end-to-end proof,
//! exactly as the retiring suite said of itself.
//!
//! # A consumer that is not this repository
//!
//! The stub workspace is `widget`, not `batten`. The shell carried `BIN=batten`;
//! the verb reads the package, its binary and its version out of the workspace,
//! and a fixture spelling this repository's own crate could not show that.
//
// carried: mise-tasks/dist.sh crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs runs:batten+dist
// carried: tests/dist.bats crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs
//
// carried: "windows targets are detected by triple, not by host" crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs
// carried: "unix targets are not windows targets" crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs
// carried: "archive stem is name-vversion-target" crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs
// carried: "archive extension is keyed off the target, not the host" crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs
// carried: "archive stem carries the target, so two targets never collide" crates/batten/src/dist.rs kind:verb crates/batten/tests/it/dist.rs
// changed: "the version comes from Cargo.toml, never from an argument" crates/batten/src/dist.rs kind:verb the version is still read and never passed, but from `cargo metadata`'s package version rather than the first `version = "…"` line of the root manifest: that line was the workspace's, and the package cargo builds is the authority the archive must not lie about; asserted by `the_stem_is_named_from_the_workspace_and_nothing_is_built`
// changed: "a missing version in Cargo.toml is an error, not an empty name" crates/batten/src/dist.rs kind:verb still refused rather than named empty, now as could-not-look (exit 3) over `cargo metadata`'s package rather than exit 1 over a scraped line; asserted by `a_package_with_no_version_is_refused_and_nothing_is_built`
// carried: "no target argument is a usage error" crates/batten/tests/it/dist.rs
// carried: "--help succeeds and does not build" crates/batten/tests/it/dist.rs
// carried: "an unknown build tool is refused before anything is compiled" crates/batten/tests/it/dist.rs

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{at_root, batten, scratch_outside_tree, stderr, stdout, write};

use std::path::{Path, PathBuf};
use std::process::Output;

use batten::exit::ExitCode;

/// A stand-in for `cargo` and `cross`, first on `PATH`.
///
/// It logs every invocation, answers `metadata` from a file, and for a build
/// writes the binary where the declared target directory says the builder
/// would — unless told to fail, or to write nothing.
const STUB: &str = r#"#!/usr/bin/env bash
printf '%s %s\n' "$(basename "$0")" "$*" >>"$STUB_LOG"
if [ "${1:-}" = metadata ]; then cat "$STUB_METADATA"; exit 0; fi
if [ -n "${STUB_FAIL:-}" ]; then echo "error: the stub build failed" >&2; exit 101; fi
[ -n "${STUB_NOBIN:-}" ] && exit 0
t=""; b=""
while [ $# -gt 0 ]; do
  case "$1" in
  --target) t="$2"; shift ;;
  --bin) b="$2"; shift ;;
  esac
  shift
done
case "$t" in *-windows-*) b="$b.exe" ;; esac
mkdir -p "$STUB_TARGET/$t/dist"
printf 'not really a binary\n' >"$STUB_TARGET/$t/dist/$b"
"#;

/// One scratch workspace: its root, its stub directory and the stub's log.
struct Bench {
    root: PathBuf,
    stubs: PathBuf,
    log: PathBuf,
}

/// A workspace whose one member `widget` declares the given version and binaries.
fn bench(name: &str, version: &str, bins: &[&str]) -> Bench {
    let root = crate::common::scratch_repo(&format!("dist-{name}"));
    let stubs = root.join(".stubs");
    for program in ["cargo", "cross"] {
        write(&stubs, program, STUB);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(stubs.join(program), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
    }
    let mut targets: Vec<batten_facts::json::Value> = bins
        .iter()
        .map(|bin| batten_facts::json::json!({"kind": ["bin"], "name": bin}))
        .collect();
    targets.push(batten_facts::json::json!({"kind": ["lib"], "name": "widget"}));
    let id = "widget 0.0.0 (path+file:///widget)";
    let metadata = batten_facts::json::json!({
        "packages": [{"id": id, "name": "widget", "version": version, "targets": targets}],
        "workspace_members": [id],
        "workspace_root": root.to_string_lossy(),
        "target_directory": root.join("target").to_string_lossy(),
    });
    write(&root, ".stubs/metadata.json", &metadata.to_string());
    let log = root.join(".stubs/log");
    Bench { root, stubs, log }
}

/// Run `batten dist <args>` in the bench with the stubs first on `PATH`.
fn dist(bench: &Bench, args: &[&str], env: &[(&str, &str)]) -> Output {
    let path = std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default());
    let mut paths = vec![bench.stubs.clone()];
    paths.extend(std::env::split_paths(&path));
    let mut command = batten();
    command
        .current_dir(&bench.root)
        .arg("dist")
        .args(args)
        .env("PATH", std::env::join_paths(paths).unwrap())
        .env("STUB_LOG", &bench.log)
        .env("STUB_METADATA", bench.stubs.join("metadata.json"))
        .env("STUB_TARGET", bench.root.join("target"))
        // An ambient builder (a release leg's own) must not pick the case's.
        .env_remove("DIST_BUILD_TOOL");
    for (name, value) in env {
        command.env(name, value);
    }
    command.streamed_output().expect("run batten dist")
}

/// Every stub invocation, in order.
fn calls(bench: &Bench) -> Vec<String> {
    batten::fsio::stream::source_text(&bench.log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn opens_with(path: &Path, magic: &[u8]) -> bool {
    batten::fsio::stream::source_bytes(path).is_ok_and(|bytes| bytes.starts_with(magic))
}

#[test]
fn the_stem_is_named_from_the_workspace_and_nothing_is_built() {
    // UNIX ONLY: the stub builders are `bash` scripts, which a Windows runner
    // cannot put first on `PATH` as `cargo`.
    if !cfg!(unix) {
        return;
    }
    let bench = bench("stem", "1.2.3", &["widget"]);
    let output = dist(&bench, &["x86_64-unknown-linux-gnu", "--stem"], &[]);
    assert_eq!(
        output.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&output)
    );
    assert_eq!(stdout(&output), "widget-v1.2.3-x86_64-unknown-linux-gnu\n");
    // The version and the name are the workspace's, read — nothing was passed.
    assert_eq!(
        calls(&bench),
        vec!["cargo metadata --no-deps --format-version 1".to_owned()],
        "--stem reads the workspace and builds nothing"
    );
}

/// The retired program answered `--stem` before it ever read `DIST_BUILD_TOOL`,
/// so a builder it would refuse for a build never refuses a stem: the SBOM step
/// naming its asset must not fail over a leg's builder it does not use.
#[test]
fn the_stem_is_answered_whatever_builder_is_named() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("stem-bogus", "1.2.3", &["widget"]);
    let output = dist(
        &bench,
        &["x86_64-unknown-linux-gnu", "--stem"],
        &[("DIST_BUILD_TOOL", "bogus")],
    );
    assert_eq!(
        output.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&output)
    );
    assert_eq!(stdout(&output), "widget-v1.2.3-x86_64-unknown-linux-gnu\n");
    assert_eq!(
        calls(&bench),
        vec!["cargo metadata --no-deps --format-version 1".to_owned()],
        "--stem builds nothing, whatever builder is named"
    );
}

#[test]
fn a_build_stages_a_tar_gz_and_prints_two_pointers_and_nothing_else() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("tar", "1.2.3", &["widget"]);
    let output = dist(&bench, &["x86_64-unknown-linux-gnu"], &[]);
    assert_eq!(
        output.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&output)
    );
    // KEY=VALUE and nothing else, so a workflow can append it to
    // `$GITHUB_OUTPUT` unchanged — a stray line there is a failed step.
    assert_eq!(
        stdout(&output),
        "archive=dist/widget-v1.2.3-x86_64-unknown-linux-gnu.tar.gz\n\
         binary=target/x86_64-unknown-linux-gnu/dist/widget\n"
    );
    assert!(
        opens_with(
            &bench
                .root
                .join("dist/widget-v1.2.3-x86_64-unknown-linux-gnu.tar.gz"),
            &[0x1f, 0x8b]
        ),
        "the archive is a gzip stream"
    );
    assert!(
        calls(&bench).contains(
            &"cargo auditable build --locked --profile dist --target x86_64-unknown-linux-gnu \
              --bin widget"
                .to_owned()
        ),
        "the host build is locked, auditable and on the dist profile: {:?}",
        calls(&bench)
    );
}

#[test]
fn a_windows_target_ships_a_zip_of_the_exe() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("zip", "1.2.3", &["widget"]);
    let output = dist(
        &bench,
        &["x86_64-pc-windows-gnu", "--build-tool", "zigbuild"],
        &[],
    );
    assert_eq!(
        output.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        stdout(&output),
        "archive=dist/widget-v1.2.3-x86_64-pc-windows-gnu.zip\n\
         binary=target/x86_64-pc-windows-gnu/dist/widget.exe\n"
    );
    assert!(
        opens_with(
            &bench
                .root
                .join("dist/widget-v1.2.3-x86_64-pc-windows-gnu.zip"),
            b"PK"
        ),
        "the archive is a zip"
    );
    assert!(
        calls(&bench)
            .iter()
            .any(|call| call.starts_with("cargo auditable zigbuild --locked")),
        "{:?}",
        calls(&bench)
    );
}

#[test]
fn a_cross_build_is_not_wrapped_in_auditable() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("cross", "1.2.3", &["widget"]);
    let output = dist(
        &bench,
        &["aarch64-unknown-linux-musl", "--build-tool", "cross"],
        &[],
    );
    assert_eq!(
        output.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&output)
    );
    let calls = calls(&bench);
    assert!(
        calls.contains(
            &"cross build --locked --profile dist --target aarch64-unknown-linux-musl --bin widget"
                .to_owned()
        ),
        "{calls:?}"
    );
    assert!(
        !calls.iter().any(|call| call.contains("auditable")),
        "composition inside the container is unmeasured (CLOUD-263): {calls:?}"
    );
}

#[test]
fn an_unknown_build_tool_is_refused_before_anything_runs() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("bogus-tool", "1.2.3", &["widget"]);
    let output = dist(
        &bench,
        &["x86_64-unknown-linux-gnu", "--build-tool", "bogus"],
        &[],
    );
    assert_eq!(output.status.code(), Some(ExitCode::Usage.code()));
    assert!(
        stderr(&output).contains("must be cargo, cross, or zigbuild"),
        "{}",
        stderr(&output)
    );
    assert!(calls(&bench).is_empty(), "nothing ran: {:?}", calls(&bench));
}

/// The retired program read its builder ONLY from `DIST_BUILD_TOOL`, and the
/// suite exercised exactly that spelling; the verb still honours it when no flag
/// names one, and refuses an unknown one before anything runs.
#[test]
fn the_environment_names_the_builder_when_no_flag_does() {
    if !cfg!(unix) {
        return;
    }
    let refused_bench = bench("env-bogus", "1.2.3", &["widget"]);
    let refused = dist(
        &refused_bench,
        &["x86_64-unknown-linux-gnu"],
        &[("DIST_BUILD_TOOL", "bogus")],
    );
    assert_eq!(refused.status.code(), Some(ExitCode::Usage.code()));
    assert!(
        stderr(&refused).contains("must be cargo, cross, or zigbuild"),
        "{}",
        stderr(&refused)
    );
    assert!(
        calls(&refused_bench).is_empty(),
        "nothing ran: {:?}",
        calls(&refused_bench)
    );

    let honoured_bench = bench("env-cross", "1.2.3", &["widget"]);
    let honoured = dist(
        &honoured_bench,
        &["aarch64-unknown-linux-musl"],
        &[("DIST_BUILD_TOOL", "cross")],
    );
    assert_eq!(
        honoured.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&honoured)
    );
    assert!(
        calls(&honoured_bench)
            .iter()
            .any(|call| call.starts_with("cross build --locked")),
        "the environment's builder ran: {:?}",
        calls(&honoured_bench)
    );

    let flagged_bench = bench("env-flag", "1.2.3", &["widget"]);
    let flagged = dist(
        &flagged_bench,
        &["x86_64-unknown-linux-gnu", "--build-tool", "cargo"],
        &[("DIST_BUILD_TOOL", "cross")],
    );
    assert_eq!(
        flagged.status.code(),
        Some(ExitCode::Success.code()),
        "{}",
        stderr(&flagged)
    );
    assert!(
        !calls(&flagged_bench)
            .iter()
            .any(|call| call.starts_with("cross ")),
        "the flag outranks the environment: {:?}",
        calls(&flagged_bench)
    );
}

#[test]
fn no_target_is_a_usage_error_and_help_builds_nothing() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("usage", "1.2.3", &["widget"]);
    let bare = dist(&bench, &[], &[]);
    assert_eq!(bare.status.code(), Some(ExitCode::Usage.code()));
    let help = dist(&bench, &["--help"], &[]);
    assert_eq!(help.status.code(), Some(ExitCode::Success.code()));
    assert!(stdout(&help).contains("dist"), "{}", stdout(&help));
    assert!(calls(&bench).is_empty(), "{:?}", calls(&bench));
}

#[test]
fn a_package_with_no_version_is_refused_and_nothing_is_built() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("no-version", "", &["widget"]);
    let output = dist(&bench, &["x86_64-unknown-linux-gnu"], &[]);
    assert_eq!(output.status.code(), Some(ExitCode::Internal.code()));
    assert!(
        stderr(&output).contains("declares no version"),
        "{}",
        stderr(&output)
    );
    assert!(stdout(&output).is_empty(), "no partial answer");
    assert_eq!(calls(&bench).len(), 1, "metadata only: {:?}", calls(&bench));
}

#[test]
fn a_workspace_with_two_binaries_is_refused_rather_than_guessed() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("two-bins", "1.2.3", &["widget", "helper"]);
    let output = dist(&bench, &["x86_64-unknown-linux-gnu", "--stem"], &[]);
    assert_eq!(output.status.code(), Some(ExitCode::Internal.code()));
    assert!(
        stderr(&output).contains("2 binary targets"),
        "{}",
        stderr(&output)
    );
    assert!(stdout(&output).is_empty(), "no stem for a guess");
}

#[test]
fn a_failed_build_is_could_not_look_and_names_the_compilers_reason() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("fails", "1.2.3", &["widget"]);
    let output = dist(&bench, &["x86_64-unknown-linux-gnu"], &[("STUB_FAIL", "1")]);
    assert_eq!(output.status.code(), Some(ExitCode::Internal.code()));
    let cause = stderr(&output);
    assert!(cause.contains("the stub build failed"), "{cause}");
    assert!(cause.contains("exited 101"), "{cause}");
    assert!(
        stdout(&output).is_empty(),
        "no pointer to an archive that is not there"
    );
}

#[test]
fn a_build_that_writes_no_binary_is_refused() {
    if !cfg!(unix) {
        return;
    }
    let bench = bench("no-binary", "1.2.3", &["widget"]);
    let output = dist(
        &bench,
        &["x86_64-unknown-linux-gnu"],
        &[("STUB_NOBIN", "1")],
    );
    assert_eq!(output.status.code(), Some(ExitCode::Internal.code()));
    assert!(
        stderr(&output)
            .contains("expected a binary at target/x86_64-unknown-linux-gnu/dist/widget"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn outside_a_workspace_is_could_not_look() {
    // No stub: a directory `cargo metadata` cannot read as a workspace is
    // could-not-look, never a stem invented from nothing.
    // OUTSIDE THE TREE: under `target/` cargo would walk up and find this
    // repository's own workspace, and the case would read batten's stem.
    let dir = scratch_outside_tree("batten-dist", "no-workspace");
    let output = crate::common::run_in_output(&dir, ["dist", "x86_64-unknown-linux-gnu", "--stem"])
        .expect("run batten dist");
    assert_eq!(output.status.code(), Some(ExitCode::Internal.code()));
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
}

/// The retired program and suite are gone, and the task name the release
/// workflow calls still answers, through the verb.
#[test]
fn the_retired_program_is_gone_and_its_task_name_survives() {
    for path in ["mise-tasks/dist.sh", "tests/dist.bats"] {
        assert!(
            !at_root(path).exists(),
            "{path} is retired and must not be back"
        );
    }
    let tasks = batten::fsio::stream::source_text(at_root("mise.toml")).expect("mise.toml");
    assert!(
        tasks.contains("[tasks.dist]"),
        "the task name the release workflow calls is declared rather than auto-discovered"
    );
    assert!(
        tasks.contains(r#"run = "cargo run --quiet --locked -p batten -- dist""#),
        "and it calls the successor verb"
    );
}

/// EVERY PACKAGE CHANNEL NAMES ITS GENERATOR, AND THE RELEASE RUNS IT
/// (CLOUD-2298). A channel is a promise to a user of some package manager, so
/// each one is held to two committed facts: the generator's own config declares
/// it, and the release workflow (or, for nix, the flake) produces it. Nothing
/// here is hand-rolled; each needle is a generator's config or invocation.
#[test]
fn every_declared_channel_names_its_generator() {
    let dist_config = crate::common::dist_config();
    // The release is two files since CLOUD-2554: `dist.yml`'s legs and the
    // global steps `release-artifacts.yml` runs after calling it.
    let release = [
        ".github/workflows/release-artifacts.yml",
        ".github/workflows/dist.yml",
    ]
    .map(|path| batten::fsio::stream::source_text(at_root(path)).expect(path))
    .concat();
    let installers: Vec<&str> = dist_config["dist"]["installers"]
        .as_array()
        .expect("dist-workspace.toml declares its installers")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();

    // cargo-dist: declared in its config, produced by its global or local step.
    for (channel, asset) in [
        ("shell", "target/distrib/batten-installer.sh"),
        ("powershell", "target/distrib/batten-installer.ps1"),
        ("homebrew", "target/distrib/batten.rb"),
        ("npm", "target/distrib/batten-npm-package.tar.gz"),
        ("msi", "steps.dist.outputs.msi"),
    ] {
        assert!(
            installers.contains(&channel),
            "cargo-dist must declare the {channel} installer"
        );
        assert!(
            release.contains(asset),
            "the release must publish the {channel} channel's {asset}"
        );
    }

    // nfpm: one config, three Linux formats, each packed by the release.
    let nfpm = batten::fsio::stream::source_text(at_root("nfpm.yaml")).expect("nfpm.yaml");
    assert!(nfpm.contains("name: batten"), "nfpm.yaml packages batten");
    for packager in ["deb", "rpm", "apk"] {
        assert!(
            release.contains(&format!(
                "nfpm package --config nfpm.yaml --packager {packager}"
            )),
            "the release must pack the {packager} channel with nfpm"
        );
    }

    // Chocolatey: a nuspec wrapping dist's MSI, packed by the release.
    let nuspec = batten::fsio::stream::source_text(at_root("packaging/chocolatey/batten.nuspec"))
        .expect("the Chocolatey nuspec");
    assert!(
        nuspec.contains("batten-x86_64-pc-windows-gnu.msi"),
        "the Chocolatey package carries dist's MSI"
    );
    assert!(
        release.contains("choco pack packaging/chocolatey/batten.nuspec"),
        "the release must pack the Chocolatey channel"
    );

    // nix: nixpkgs' own Rust builder over the committed lockfile, pinned.
    let flake = batten::fsio::stream::source_text(at_root("flake.nix")).expect("flake.nix");
    assert!(
        flake.contains("rustPlatform.buildRustPackage")
            && flake.contains("cargoLock.lockFile = ./Cargo.lock"),
        "the flake builds with nixpkgs' Rust builder from Cargo.lock"
    );
    assert!(
        at_root("flake.lock").is_file(),
        "the flake's inputs are locked"
    );
}

/// One workflow under `.github/workflows/`, parsed.
fn workflow(name: &str) -> yaml_rust2::Yaml {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.github/workflows")
        .join(name);
    let text = batten::fsio::stream::source_text(&path).expect("the workflow reads");
    yaml_rust2::YamlLoader::load_from_str(&text)
        .expect("the workflow parses as YAML")
        .remove(0)
}

/// THE RELEASE BUILD IS MARKED BY ITS TAG (CLOUD-2903): `dist.yml`'s `dist` job
/// carries `BATTEN_RELEASE_TAG` as the draft's tag, job-wide, so the release
/// build stamps the package version as its identity; and no other workflow
/// names the marker, so no other build can claim to be the release.
#[test]
fn the_release_build_is_marked_by_its_tag() {
    let dist = workflow("dist.yml");
    assert_eq!(
        dist["jobs"]["dist"]["env"]["BATTEN_RELEASE_TAG"].as_str(),
        Some("${{ inputs.tag }}")
    );
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "dist.yml" {
            continue;
        }
        let text = batten::fsio::stream::source_text(entry.path()).unwrap();
        assert!(
            !text.contains(batten::build_identity::RELEASE_MARKER),
            "{name} names the release marker"
        );
    }
}

/// A DEV PRE-RELEASE IS PUBLISHED UNDER THE `dev/` NAMESPACE (CLOUD-2903),
/// drafts served, as a draft then a non-latest pre-release; and the tag the
/// workflow spells is the one `engine::forge_tag` fetches a dev pin from.
#[test]
fn a_dev_prerelease_is_published_under_the_dev_namespace() {
    let dev = workflow("dev-prerelease.yml");
    assert!(
        ["resolve", "build", "publish"]
            .iter()
            .all(|job| dev["jobs"][*job]["if"]
                .as_str()
                .is_none_or(|guard| !guard.contains("draft"))),
        "drafts are served"
    );
    let published = workflow("dev-publish.yml");
    let publish = published["jobs"]["publish"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .filter_map(|step| step["run"].as_str())
        .find(|run| run.contains("gh release create"))
        .expect("a step publishes");
    let spelled = format!("tag=\"{}v${{version}}\"", batten::engine::DEV_TAG_PREFIX);
    assert!(
        publish.lines().any(|line| line.trim() == spelled),
        "{publish}"
    );
    assert!(publish.contains("gh release create"), "{publish}");
    // The shell's `${identity%%+*}` is `forge_tag`'s drop of the metadata.
    let identity = "0.0.222-dev.pr1290.20261124120000+abcdef012345";
    let shell = format!(
        "{}v{}",
        batten::engine::DEV_TAG_PREFIX,
        identity.split('+').next().unwrap()
    );
    assert_eq!(batten::engine::forge_tag(&format!("v{identity}")), shell);
}

/// The `publish` job's steps that carry a `run:` body, in order.
fn dev_publish_runs() -> Vec<String> {
    workflow("dev-publish.yml")["jobs"]["publish"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .filter_map(|step| step["run"].as_str().map(str::to_owned))
        .collect()
}

/// The whitespace-split words of the first line in `body` starting `prefix`.
fn words_of<'a>(body: &'a str, prefix: &str) -> Vec<&'a str> {
    body.lines()
        .map(str::trim)
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("{prefix}: {body}"))
        .split_whitespace()
        .collect()
}

/// `#MUTANT dev-prerelease-flagged` reddens here. A published dev release
/// flagged a pre-release is read by the released engine's freeze as a release
/// whose land is owed, and freezes every fast-forward (CLOUD-2954). The draft
/// keeps its flag; the PUBLISH carries exactly `--draft=false
/// --prerelease=false --latest=false`, word for word.
#[test]
fn a_dev_publish_never_carries_the_flag_the_freeze_reads() {
    let runs = dev_publish_runs();
    let publish = runs
        .iter()
        .find(|run| run.contains("gh release create"))
        .expect("a step publishes");
    assert_eq!(
        words_of(publish, "gh release edit \"$tag\""),
        [
            "gh",
            "release",
            "edit",
            "\"$tag\"",
            "--draft=false",
            "--prerelease=false",
            "--latest=false"
        ],
        "{publish}"
    );
}

/// `#MUTANT dev-prerelease-on-push` reddens here. A dev build is cut on
/// request by manual dispatch and on nothing else (CLOUD-2903): no open, push
/// or ready of a pull request starts one.
#[test]
fn the_dev_publish_runs_only_when_dispatched() {
    let doc = workflow("dev-prerelease.yml");
    let triggers: Vec<&str> = doc["on"]
        .as_hash()
        .expect("the triggers are a map")
        .keys()
        .filter_map(yaml_rust2::Yaml::as_str)
        .collect();
    assert_eq!(triggers, ["workflow_dispatch"]);
    let inputs: Vec<&str> = doc["on"]["workflow_dispatch"]["inputs"]
        .as_hash()
        .expect("the dispatch takes inputs")
        .keys()
        .filter_map(yaml_rust2::Yaml::as_str)
        .collect();
    assert_eq!(inputs, ["pr"], "its one input is the pull request number");
}

/// `#MUTANT dev-prerelease-unnumbered` reddens here. A dispatched run has no
/// `refs/pull/<N>` in `GITHUB_REF`, so the build step sets `BATTEN_BUILD_PR`
/// from the input, and the identity is `pr<N>`'s (CLOUD-2903).
#[test]
fn a_dispatched_build_carries_the_pull_requests_number() {
    let doc = workflow("dev-prerelease.yml");
    // The build is `dist.yml`'s (CLOUD-2989): the dispatch passes the number
    // as `pr`, and the called job stamps it job-wide.
    assert_eq!(
        doc["jobs"]["build"]["with"]["pr"].as_str(),
        Some("${{ inputs.pr }}")
    );
    assert_eq!(
        workflow("dist.yml")["jobs"]["dist"]["env"][batten::build_identity::BUILD_PR].as_str(),
        Some("${{ inputs.pr }}")
    );
    let resolve = doc["jobs"]["resolve"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .filter_map(|step| step["run"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        resolve.contains("a fork's head is never published"),
        "{resolve}"
    );
}

/// `#MUTANT dev-prerelease-cancels-started` reddens here. A second dispatch
/// for the same pull request waits behind a started run and never cancels it
/// (CLOUD-2903); the build it publishes is the head the run resolved when it
/// started, never the pull request's newest head.
#[test]
fn a_second_dispatch_never_cancels_a_started_dev_publish() {
    let doc = workflow("dev-prerelease.yml");
    assert_eq!(
        doc["concurrency"]["cancel-in-progress"].as_bool(),
        Some(false),
        "a started dev publish finishes"
    );
    assert_eq!(
        doc["concurrency"]["group"].as_str(),
        Some("dev-prerelease-${{ inputs.pr }}")
    );
    let publish = dev_publish_runs().join("\n");
    assert!(publish.contains("--target \"$SHA\""), "{publish}");
    // The publish half is `dev-publish.yml` (CLOUD-2907): the caller passes the
    // head it resolved, and the called job publishes exactly that.
    assert_eq!(
        doc["jobs"]["publish"]["with"]["sha"].as_str(),
        Some("${{ needs.resolve.outputs.sha }}"),
        "the publish is handed the sha it built"
    );
    let published = workflow("dev-publish.yml");
    let sha = published["jobs"]["publish"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .find_map(|step| step["env"]["SHA"].as_str())
        .expect("the publish names the sha it built");
    assert_eq!(sha, "${{ inputs.sha }}");
}

/// A DEV PIN IS REFUSED AT LAND AS A SOURCE PIN IS (CLOUD-2903): `engine gate
/// --landing`, which `engine-pin-land-check` runs when `land` readies, answers
/// a dev pin with the source pin's words and exit, before anything is fetched.
/// The task is one of the land body gates, so the lap that lands runs it.
#[test]
fn a_dev_pin_is_refused_at_land_as_a_source_pin_is() {
    let dir = crate::common::scratch("dev-pin-never-lands");
    write(
        &dir,
        "batten.toml",
        "version = 1\nengine = { release = \"v0.0.222-dev.pr1276.20261128054722+52134973caec\" }\n",
    );
    crate::common::init_repo(&dir);
    let out =
        crate::common::run_in_output(&dir, ["engine", "gate", "--landing"]).expect("run batten");
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{text}");
    assert!(
        text.trim_end().ends_with(
            "engine pin dev v0.0.222-dev.pr1276.20261128054722+52134973caec never lands: pin a release with `batten engine pin <tag>`; revert nothing: comment out the `batten.toml` keys that release cannot read, land and release, then uncomment them in a follow-up"
        ),
        "{text}"
    );
    let manifest = batten::fsio::stream::source_text(at_root("mise.toml")).unwrap();
    let gates = manifest
        .lines()
        .find_map(|line| line.trim().strip_prefix("LAND_BODY_GATES = "))
        .expect("the land body gates are declared");
    assert!(
        gates
            .split('|')
            .any(|gate| gate.trim_matches('"') == "mise run engine-pin-land-check"),
        "{gates}"
    );
    assert!(
        manifest.contains("engine gate --landing"),
        "the task asks as the landing lap"
    );
}

/// `#MUTANT dev-prerelease-unflag-widened` reddens here. A step ahead of the
/// publish unflags every published release under `dev/` still flagged a
/// pre-release (CLOUD-2954), selecting by that prefix and nothing wider.
#[test]
fn a_dev_release_already_flagged_is_unflagged_before_the_publish() {
    let runs = dev_publish_runs();
    let publish = runs
        .iter()
        .position(|run| run.contains("gh release create"))
        .expect("a step publishes");
    let unflag = runs
        .iter()
        .position(|run| run.contains("gh release list"))
        .expect("a step lists the releases to unflag");
    assert!(unflag < publish, "the unflag runs before the publish");
    let body = &runs[unflag];
    assert!(
        words_of(body, "gh release list").contains(&"--exclude-drafts"),
        "{body}"
    );
    assert!(
        body.contains(
            "--jq '.[] | select(.isPrerelease) | select(.tagName | startswith(\"dev/\")) | .tagName'"
        ),
        "the selection is the dev/ prefix and nothing wider: {body}"
    );
    assert_eq!(
        words_of(body, "gh release edit"),
        [
            "gh",
            "release",
            "edit",
            "\"$tag\"",
            "--prerelease=false",
            "--latest=false"
        ],
        "{body}"
    );
}

/// `#MUTANT dev-prerelease-draft-unchecked` reddens here. A run cancelled
/// between `gh release create --draft` and the publish leaves a DRAFT under the
/// tag (CLOUD-2903, review of #1291 LOW 6); the next run on the same head must
/// complete it, never read it as done, or `releases/download/dev/…` 404s for a
/// pin that names it.
#[test]
fn a_cancelled_runs_draft_is_published_not_stranded() {
    let published = workflow("dev-publish.yml");
    let publish = published["jobs"]["publish"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .filter_map(|step| step["run"].as_str())
        .find(|run| run.contains("gh release create"))
        .expect("a step publishes");
    let lines: Vec<&str> = publish.lines().map(str::trim).collect();
    let at = |needle: &str| {
        lines
            .iter()
            .position(|line| line.starts_with(needle))
            .unwrap_or_else(|| panic!("{needle}: {publish}"))
    };
    assert!(publish.contains("--json isDraft"), "{publish}");
    let (done, draft, absent, edit) = (at("false)"), at("true)"), at("*)"), at("gh release edit"));
    assert_eq!(
        lines[done + 1],
        "exit 0",
        "only a PUBLISHED release is done"
    );
    // A draft is published only when it carries this run's asset names, and
    // refused by name otherwise: never overwritten (`--clobber` is the release
    // guard's alone).
    let check = at("if [ \"$have\" != \"$want\" ]; then");
    assert!(
        draft < check && check < absent,
        "the draft arm checks its assets: {publish}"
    );
    assert_eq!(lines[check + 2], "exit 1", "an incomplete draft is refused");
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("gh release") && line.contains("--clobber")),
        "{publish}"
    );
    assert!(
        draft < absent && absent < edit,
        "every arm but `false` reaches the publish"
    );
}
