//! Build-time tables (CLOUD-2224).
//!
//! The `o200k_base` vocabulary as a static table in the binary's read-only
//! data, so counting tokens in a hook process never BUILDS the vocabulary:
//! measured, building it at runtime cost 120-165 ms and ~53 MiB per process
//! (tiktoken-rs) or 56-65 ms and ~70 MiB (bpe-openai), against a whole hook call
//! at p50 21-31 ms. Here it is built once, at compile time, from tiktoken-rs,
//! the one source of both the vocabulary and the pre-tokenizer pattern.
//!
//! `o200k.bin`, little-endian `u32`s then bytes:
//! `count`, `offsets[count + 1]` into the blob, `ranks[count]`, the blob — the
//! entries sorted by their bytes, so a rank is a binary search over the blob.
//!
//! No test target compiles this file; what it writes is judged where it is
//! read, by `o200k`'s parity case against tiktoken itself.
//!
//! It STAMPS THE BUILD'S IDENTITY (CLOUD-2903) as `BATTEN_BUILD_VERSION`, the
//! one value `config::VERSION` reads: the package version for the release
//! build `BATTEN_RELEASE_TAG` marks, a dev pre-release for every other build
//! (`src/build_identity.rs` decides; this script only gathers the facts).
//!
//! It also REFUSES TO BUILD a crate carrying a hand-written Rust mutation
//! marker or a second cargo-mutants argv ([`mutation_markers`], CLOUD-2253):
//! the Rust tier is cargo-mutants' alone, and a build is the one step nothing
//! skips.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

#[path = "src/mutation_markers.rs"]
mod mutation_markers;

// `pub` for the library, which declares the same file as `pub mod
// build_identity` so an integration case can render an identity; here it is
// a private module, where that visibility reaches nothing.
#[expect(
    unreachable_pub,
    reason = "the library exports these items; only this script's private copy cannot reach them (CLOUD-2903)"
)]
#[path = "src/build_identity.rs"]
mod identity;

/// The two special tokens: never produced by ordinary encoding, so never in
/// the merge table.
const SPECIAL_RANKS: [u32; 2] = [199_999, 200_018];

type Built = Result<(), Box<dyn std::error::Error>>;

fn main() -> Built {
    println!("cargo:rerun-if-changed=build.rs");
    // TEST BINARIES LINK NON-PIE ON linux-gnu (CLOUD-2904): a PIE `it` makes the
    // loader apply ~300k relocations before main, ~3 ms on every per-case
    // process. Objects stay PIC, so proc-macros and shipped musl/macOS builds are
    // untouched; only the test link changes.
    if batten_ambient::host::var_result("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && batten_ambient::host::var_result("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
    {
        println!("cargo:rustc-link-arg-tests=-no-pie");
        // `-tests` never reaches the LIB's unit-test binary, which stayed PIE
        // (CLOUD-3122). Packed relative relocations keep every target PIE and
        // shrink the loader's relocation pass to a bitmap walk.
        // Native links only: the cross legs link through cargo-zigbuild's zig
        // wrapper, which refuses `-z pack-relative-relocs` (CLOUD-3129).
        if batten_ambient::host::var_result("HOST").ok()
            == batten_ambient::host::var_result("TARGET").ok()
        {
            println!("cargo:rustc-link-arg=-Wl,-z,pack-relative-relocs");
        }
        // EVERY DEV-PROFILE TARGET LINKS NON-PIE, the lib's unit-test binary
        // included (CLOUD-2904). RELR still makes the loader write every
        // relative relocation, faulting in 3.8 MB of `.data.rel.ro`: a third
        // of a trivial lib case's instructions. `PROFILE` is `release` for
        // every profile inheriting it, `dist` included, so no shipped artifact
        // loses PIE or its ASLR.
        if batten_ambient::host::var_result("PROFILE").as_deref() == Ok("debug") {
            println!("cargo:rustc-link-arg=-no-pie");
        }
    }
    let manifest = PathBuf::from(
        batten_ambient::host::var_os("CARGO_MANIFEST_DIR")
            .ok_or("cargo sets CARGO_MANIFEST_DIR")?,
    );
    // BEFORE the tables' early return below: a rerun that returned there first
    // would leave `env!("BATTEN_BUILD_VERSION")` unset.
    stamp_identity(&manifest)?;
    refuse_hand_rolled_mutation(&manifest)?;
    let out = PathBuf::from(batten_ambient::host::var_os("OUT_DIR").ok_or("cargo sets OUT_DIR")?);
    committed_patterns(&manifest, &out)?;
    compiler_digest(&manifest, &out)?;
    schema_digest(&manifest, &out)?;
    // THE TABLES ARE BUILT ONCE PER `OUT_DIR`, which cargo keys on this package
    // and its dependencies: the scan above reruns this script on every source
    // edit, and rebuilding a 200k-entry table each time would put seconds on
    // every build for bytes that cannot have changed.
    if ["o200k.bin", "o200k_dfa.bin", "o200k_pattern.rs"]
        .iter()
        .all(|file| out.join(file).is_file())
    {
        return Ok(());
    }
    let bpe = tiktoken_rs::o200k_base()?;
    let mut entries: Vec<(Vec<u8>, u32)> = (0..=200_018_u32)
        .filter(|rank| !SPECIAL_RANKS.contains(rank))
        .filter_map(|rank| bpe.decode_bytes(&[rank]).ok().map(|bytes| (bytes, rank)))
        .collect();
    entries.sort_unstable();
    let count = u32::try_from(entries.len())?;
    let mut offsets = Vec::with_capacity(entries.len() + 1);
    let mut blob = Vec::new();
    for (bytes, _) in &entries {
        offsets.push(u32::try_from(blob.len())?);
        blob.extend_from_slice(bytes);
    }
    offsets.push(u32::try_from(blob.len())?);
    let mut table = Vec::with_capacity(4 + offsets.len() * 4 + entries.len() * 4 + blob.len());
    table.extend_from_slice(&count.to_le_bytes());
    for offset in &offsets {
        table.extend_from_slice(&offset.to_le_bytes());
    }
    for (_, rank) in &entries {
        table.extend_from_slice(&rank.to_le_bytes());
    }
    table.extend_from_slice(&blob);
    std::fs::write(out.join("o200k.bin"), &table)?;
    // THE PRE-TOKENIZER AS A DFA, built here so no process compiles a regex
    // (measured at 4.7-6.7 ms per process with fancy-regex, against a 10 ms hook
    // target). o200k's one lookahead alternative, `\s+(?!\S)`, is not
    // DFA-expressible: it becomes `\s+`, and `o200k::pieces` trims a run that
    // the lookahead would have left one character short.
    let lookahead = r"|\s+(?!\S)|\s+";
    let source = tiktoken_rs::O200K_BASE_PAT_STR;
    if !source.ends_with(lookahead) {
        return Err(format!("o200k's pattern changed shape: {source}").into());
    }
    let plain = format!("{}|\\s+", source.trim_end_matches(lookahead));
    let dfa = regex_automata::dfa::dense::Builder::new()
        .configure(
            regex_automata::dfa::dense::Config::new()
                .start_kind(regex_automata::dfa::StartKind::Anchored),
        )
        .build(&plain)?
        .to_sparse()?;
    std::fs::write(out.join("o200k_dfa.bin"), dfa.to_bytes_little_endian())?;
    let mut pattern = std::fs::File::create(out.join("o200k_pattern.rs"))?;
    writeln!(
        pattern,
        "/// `o200k_base`'s pre-tokenizer, copied from tiktoken-rs at build time.\npub const PATTERN: &str = {:?};",
        tiktoken_rs::O200K_BASE_PAT_STR
    )?;
    Ok(())
}

/// Emit `BATTEN_BUILD_VERSION`, and the rerun triggers that keep it current.
///
/// The marked release build runs no git at all. Any other build gathers HEAD's
/// branch, committer second and source digest; where git answers nothing the
/// identity is `<next>-dev.unknown`, so no build fails for want of git, and a
/// tracked input that will not read drops only the digest, with one warning.
fn stamp_identity(manifest: &Path) -> Built {
    for name in [
        identity::RELEASE_MARKER,
        identity::BUILD_PR,
        identity::BUILD_COMMITTED,
        identity::BUILD_LINE,
        identity::BUILD_SOURCE_TRACKED,
        identity::BUILD_SOURCE,
        "GITHUB_REF",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let mut facts = identity::Facts {
        package: batten_ambient::host::var_result("CARGO_PKG_VERSION")?,
        marker: batten_ambient::host::var_result(identity::RELEASE_MARKER)
            .ok()
            .filter(|marker| !marker.is_empty()),
        line: None,
        committed: None,
        digest: None,
    };
    if facts.marker.is_none()
        && let Some(repo) = open_repository(manifest)
        && let Some(top) = repo.workdir().map(Path::to_path_buf)
    {
        watch(&repo, &top);
        let branch = repo
            .head_name()
            .ok()
            .flatten()
            .map(|name| name.shorten().to_string());
        facts.line = Some(identity::line(
            batten_ambient::host::var_result(identity::BUILD_PR)
                .ok()
                .as_deref(),
            batten_ambient::host::var_result("GITHUB_REF")
                .ok()
                .as_deref(),
            branch.as_deref(),
        )?);
        facts.committed = repo
            .head_commit()
            .ok()
            .and_then(|commit| commit.time().ok())
            .and_then(|time| u64::try_from(time.seconds).ok());
        facts.digest = digest(&repo, &top);
    } else if facts.marker.is_none()
        && let Some(committed) = batten_ambient::host::var_result(identity::BUILD_COMMITTED)
            .ok()
            .and_then(|committed| committed.parse().ok())
    {
        // A SOURCE BUILD WITH NO GIT (nix, CLOUD-2903): the builder names the
        // commit second and the line, and a builder whose source IS the tracked
        // tree lets the digest be folded from the directory. So a flake build
        // reports `<next>-dev.nix.<ts>+<digest>`, honest about being a source
        // build and naming its tree, rather than `dev.unknown`.
        facts.committed = Some(committed);
        facts.line = Some(identity::line(
            batten_ambient::host::var_result(identity::BUILD_PR)
                .ok()
                .as_deref(),
            None,
            batten_ambient::host::var_result(identity::BUILD_LINE)
                .ok()
                .as_deref(),
        )?);
        if batten_ambient::host::var_result(identity::BUILD_SOURCE_TRACKED)
            .is_ok_and(|tracked| tracked == "1")
        {
            facts.digest = manifest
                .parent()
                .and_then(Path::parent)
                .and_then(digest_of_directory);
        }
    }
    // A REWRITTEN COPY IS BUILT FROM THE TREE ITS BUILDER NAMES, never from the
    // mutants a sweep wove into it.
    if facts.marker.is_none()
        && let Some(named) = identity::named_source(
            &batten_ambient::host::var_result(identity::BUILD_SOURCE).unwrap_or_default(),
        )?
    {
        facts.digest = Some(named);
    }
    // BATTEN PINS BATTEN, BY WHAT IT WAS BUILT FROM (#1276): the whole source
    // digest is baked in, so a build of a tree answers the source pin naming
    // that tree with no sidecar stamp and no exempting variable, and a build of
    // an edited tree answers no stale pin.
    println!(
        "cargo:rustc-env=BATTEN_SOURCE_DIGEST={}",
        facts.digest.as_deref().unwrap_or_default()
    );
    if let Some(digest) = facts.digest.as_mut() {
        digest.truncate(identity::DIGEST_HEX);
    }
    println!(
        "cargo:rustc-env=BATTEN_BUILD_VERSION={}",
        identity::identity(&facts)?
    );
    // THE HOST TRIPLE (CLOUD-2973): scopes a step record's run, never a key
    // (CLOUD-3044, C10).
    println!(
        "cargo:rustc-env=BATTEN_HOST_TRIPLE={}",
        batten_ambient::host::var_result("TARGET").unwrap_or_default()
    );
    Ok(())
}

/// Watch every input the identity reads, ONLY WHERE IT EXISTS: cargo reads a
/// missing `rerun-if-changed` path as stale on every build. HEAD's ref file is
/// never named (it is missing exactly when the ref is packed): `refs/heads` is
/// watched as a directory, which cargo scans recursively, so a commit on any
/// branch is seen, and a detached commit rewrites `HEAD`.
fn watch(repo: &gix::Repository, top: &Path) {
    let mut watched: Vec<PathBuf> = ["crates", "Cargo.toml", "Cargo.lock"]
        .iter()
        .map(|path| top.join(path))
        .collect();
    // Where `git rev-parse --git-path` puts each: a worktree's own HEAD and
    // index live in its git dir, the refs in the common dir it shares.
    watched.extend(["HEAD", "index"].map(|path| repo.git_dir().join(path)));
    watched
        .extend(["packed-refs", "refs/heads", "reftable"].map(|path| repo.common_dir().join(path)));
    for path in watched.iter().filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

/// The source digest over the INDEX's engine inputs, whole, as `engine stamp`
/// computes it (the identity keeps its first [`identity::DIGEST_HEX`] hex; the
/// binary carries all of it, so it answers a source pin itself): tracked membership,
/// the bytes on disk. `None` when git answers nothing, there is no input, or a
/// tracked input will not read (deleted but not yet `git rm`'d), which prints
/// one warning naming it.
fn digest(repo: &gix::Repository, top: &Path) -> Option<String> {
    let index = repo.index_or_empty().ok()?;
    let mut inputs = BTreeMap::new();
    for entry in index.entries() {
        let Ok(path) = std::str::from_utf8(entry.path(&index)) else {
            continue;
        };
        // NOT the sed oracle, as `build_identity::is_input` (#1276): derived
        // from `batten.toml`, whose pin line this digest writes.
        if !(path == "Cargo.toml" || path == "Cargo.lock" || path.starts_with("crates/"))
            || path == "crates/batten/tests/fixtures/sed-oracle.tsv"
        {
            continue;
        }
        let Ok(bytes) = batten_fsio::stream::source_bytes(top.join(path)) else {
            println!(
                "cargo:warning=batten's build identity carries no source digest: {path} is tracked and will not read"
            );
            return None;
        };
        inputs.insert(path.to_owned(), bytes);
    }
    identity::source_digest(&inputs)
}

/// [`digest`] over a source directory that IS the tracked tree (a flake's
/// `src = self`): every file under `crates/`, plus `Cargo.toml` and
/// `Cargo.lock`, by its `/`-joined relative path. `None` when one will not read.
fn digest_of_directory(top: &Path) -> Option<String> {
    let mut files = Vec::new();
    every_file(&top.join("crates"), &mut files);
    files.extend(["Cargo.toml", "Cargo.lock"].map(|name| top.join(name)));
    let mut inputs = BTreeMap::new();
    for path in files {
        let relative = path
            .strip_prefix(top)
            .ok()?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        inputs.insert(relative, batten_fsio::stream::source_bytes(&path).ok()?);
    }
    identity::source_digest(&inputs)
}

/// Every file under `dir`, recursively, `target/` excluded.
fn every_file(dir: &Path, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                every_file(&path, into);
            }
        } else {
            into.push(path);
        }
    }
}

/// The repository holding `manifest`, read in process through `gix` and
/// spawning nothing, or `None` outside one. The nearest ancestor with a `.git`
/// (a directory, or a worktree's file), opened `isolated`: no global or system
/// config is read, so the script's reads stay the ones a receipt-keyed step
/// declares.
fn open_repository(manifest: &Path) -> Option<gix::Repository> {
    let top = manifest.ancestors().find(|dir| dir.join(".git").exists())?;
    gix::open_opts(top, gix::open::Options::isolated()).ok()
}

/// Refuse the build where the crate's Rust carries a mutation marker anywhere, or
/// builds a cargo-mutants argv outside its one site ([`mutation_markers`]).
/// Pointers only: `path:line`, never the line (rule 4).
fn refuse_hand_rolled_mutation(manifest: &Path) -> Built {
    let mut sources = Vec::new();
    for dir in ["src", "tests", "benches", "examples"] {
        let root = manifest.join(dir);
        // ONLY A DIRECTORY THAT EXISTS IS WATCHED: cargo reads a missing
        // `rerun-if-changed` path as stale on every build, which reran this
        // script and rebuilt the library on every mutation row (75s a row).
        if !root.is_dir() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", root.display());
        rust_files(&root, &mut sources);
    }
    sources.push(manifest.join("build.rs"));
    let mut markers = Vec::new();
    let mut argv_sites = Vec::new();
    for path in &sources {
        let Ok(text) = batten_fsio::stream::source_text(path) else {
            continue;
        };
        // `/`-joined on every host: `display()` renders `src\mutate.rs` on
        // Windows, which never equals `CARGO_MUTANTS_SITE` and failed the
        // one-site check on the file it names (x86_64-pc-windows-gnu dist).
        let relative = path
            .strip_prefix(manifest)
            .unwrap_or(path)
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        markers.extend(
            mutation_markers::marker_lines(&text)
                .into_iter()
                .map(|line| format!("{relative}:{line}")),
        );
        let argv = text.matches(mutation_markers::CARGO_MUTANTS_ARGV).count();
        if argv > 0 {
            argv_sites.push((relative, argv));
        }
    }
    if !markers.is_empty() {
        return Err(format!(
            "hand-written Rust mutation marker(s) at {}: cargo-mutants owns every Rust source and \
             reads none of them (CLOUD-2253); delete them",
            markers.join(", ")
        )
        .into());
    }
    let one_site = argv_sites.len() == 1
        && argv_sites[0] == (mutation_markers::CARGO_MUTANTS_SITE.to_owned(), 1);
    if !one_site {
        let sites: Vec<String> = argv_sites
            .iter()
            .map(|(path, count)| format!("{path} ({count})"))
            .collect();
        return Err(format!(
            "a cargo-mutants argv is built at [{}], not once in {}: cargo-mutants runs as \
             itself through `mutate::cargo_mutants_argv`, never a second harness (CLOUD-2253)",
            sites.join(", "),
            mutation_markers::CARGO_MUTANTS_SITE
        )
        .into());
    }
    Ok(())
}

/// Every `.rs` file under `dir`, recursively; a missing directory is none.
fn rust_files(dir: &Path, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            into.push(path);
        }
    }
}

/// The committed `[[pattern]]` rows as a Rust table, for test builds
/// (CLOUD-2697).
///
/// A case that judges with the committed grammar paid ~17 ms to parse the whole
/// root `batten.toml` for 179 rows before compiling ~5 ms of regexes. Parsed here,
/// once per build, a case pays only the compile. A packaged crate carries no root
/// config, so the table is empty there, as the runtime read's default was.
/// The blake3 digest of `policy.rs`, `ast_walk.rs` and `ast_node.rs`, in that
/// order, as a 32-byte array literal for `policy::compiler_digest` (CLOUD-2904):
/// the guard and the refusals a load compiles under live in the second, and the
/// rendering the rest read in the third. The bytes are fixed when the crate
/// builds, and hashing their 470 KB again in every process was 1.2M of a warm
/// `ci_parity` case's instructions (callgrind, 12 Dec).
fn compiler_digest(manifest: &Path, out: &Path) -> Built {
    let mut hasher = blake3::Hasher::new();
    for file in [
        "src/policy.rs",
        "src/policy/ast_walk.rs",
        "src/policy/ast_node.rs",
    ] {
        let source = manifest.join(file);
        println!("cargo:rerun-if-changed={}", source.display());
        hasher.update(&batten_fsio::stream::source_bytes(&source)?);
    }
    let digest = hasher.finalize();
    let bytes: Vec<String> = digest
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte}"))
        .collect();
    std::fs::write(
        out.join("compiler_digest.rs"),
        format!("[{}]", bytes.join(", ")),
    )?;
    Ok(())
}

/// `mutate/schema.rs`'s blake3 digest as a 32-byte array literal, for
/// `mutate::schema::Derived::at` (CLOUD-2904): the code half of every derived
/// artifact's version. Hashing its 1 MB again in every process was 3.5M of a
/// warm `step_journal` case's instructions (callgrind, 12 Dec).
fn schema_digest(manifest: &Path, out: &Path) -> Built {
    let source = manifest.join("src/mutate/schema.rs");
    println!("cargo:rerun-if-changed={}", source.display());
    let digest = blake3::hash(&batten_fsio::stream::source_bytes(&source)?);
    let bytes: Vec<String> = digest
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte}"))
        .collect();
    std::fs::write(
        out.join("schema_digest.rs"),
        format!("[{}]", bytes.join(", ")),
    )?;
    Ok(())
}

fn committed_patterns(manifest: &Path, out: &Path) -> Built {
    // THE ONE READ OF THE CHECKOUT CONFIG a build script can make: it has no `common`.
    // The workspace root by its components, never `../..`: the step trace
    // matches a read against its declared inputs by the path as spelled, and
    // `crates/batten/../../batten.toml` matched no input (CLOUD-2697).
    let config = manifest
        .ancestors()
        .nth(2)
        .unwrap_or(manifest)
        .join("batten.toml");
    println!("cargo:rerun-if-changed={}", config.display());
    let text = batten_fsio::stream::source_text(&config).ok();
    // THE AUTHORITY'S BLAKE3, the key a test's on-disk `[[pattern]]` scan is kept
    // under (CLOUD-2904): taken here, once per build, rather than over 1.1 MB in
    // every case process (3.7M Ir a case). As stale as the table below, and no
    // staler; a case holds the two equal to the runtime hash.
    let digest = text.as_deref().map_or_else(String::new, |text| {
        blake3::hash(text.as_bytes()).to_hex().to_string()
    });
    std::fs::write(out.join("committed_config_digest.txt"), digest)?;
    let rows: Vec<(String, String)> = text
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| {
            table
                .get("pattern")
                .and_then(|rows| rows.as_array())
                .cloned()
        })
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            let text = |key: &str| row.get(key)?.as_str().map(str::to_owned);
            Some((text("id")?, text("regex")?))
        })
        .collect();
    let mut table = Vec::from(&b"&[\n"[..]);
    for (id, regex) in rows {
        writeln!(table, "    ({id:?}, {regex:?}),")?;
    }
    table.extend_from_slice(b"]\n");
    std::fs::write(out.join("committed_patterns.rs"), table)?;
    Ok(())
}
