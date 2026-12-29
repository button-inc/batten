---
batten:
  governs:
    types: [rust]
    paths:
      [
        "crates/**/tests/**",
        "crates/batten-ambient/**",
        "crates/batten-fsio/**",
        "tests/fixtures/**",
      ]
---

# Rust boundaries: one thin vertical slice per external boundary

Each external boundary is finished — cases moved — before the next starts:

1. **Seam** — a trait whose one real implementation the RUN carries
   (`Entry::with_suite`, `with_forge`, `with_files`, `with_parse_cache`); never
   a process slot or `thread_local!` (a compio task resumes on another thread).
2. **Recorded base** — an `#[ignore]` recorder captures the real system once
   under `tests/fixtures/<boundary>/`, stripping credentials and addresses;
   re-recorded when the dependency moves, its diff naming what moved.
3. **Factory** — the recording parsed to its type, plus typed overrides for the
   shapes end-to-end never reaches (the error, the empty listing, the huge
   file, the refusal, the clock past a deadline).
4. **Double** — what the dependency or its ecosystem ships (`rust/dependencies.md`);
   written here only with the reason at the code. The slice's task note records
   that search BEFORE any code. Hand-rolling what the ecosystem ships is the
   failure this step exists to stop.
5. **Contract** — real and double over the recorded base, compared; cargo-mutants
   over the double leaves no survivor; listed in `binary_spawn_ratchet.rs` `FAKES`, with
   `RECORDINGS`, and `UNRECORDED` only shrinking.
6. **Gates, one per way it can regress** — the type system (only the real
   implementation and the double implement the seam), clippy bans of the direct
   form, the hook's Rego refusal of the edit, a standing `[[codemod]]` recipe,
   the ratchets, cargo-mutants on seam and double, both runners, the case-shape
   gates (`wall_clock`, `silent_skip`, `cfg-gated-test`, `ambient_authority`),
   hk and `verify`.

**The seams** (seam on the run · recorded base · double · real only where ·
never):

- **filesystem:** `fsio::files::Files` (`Entry::with_files`) · owed · `vfs`
  `MemoryFS`; `Memory::seeded` = `OverlayFS` over the recording · git through
  gix, durability, spawned children · `std::fs` or `temp_dir()` in a case.
- **engine:** the library in process (`common::run_in`) · — · — · the process
  boundary is the subject · `common::batten()` for a lap the case does not kill.
- **host environment:** `ParseCache::with_host_env`, `with_lap_env` · per
  harness, owed · a stated `HostEnv` · — · `std::env::set_var`; a process slot.
- **git:** gix in process · `gix-testtools` scripts, built once · `git_cli`,
  `smart_http` · the git CLI is the subject · `git add` + `git commit` per case.
- **HTTP, forge:** `rest::RunForge` + `fetch::Answering` · httpmock recordings
  per harness and route · httpmock playback; `memory_www`, `memory_host` · the
  recorder, a spawned engine · a hand-typed body; a hand-built TLS server.
- **byte streams:** `exec` child output · owed · compio's `&[u8]`,
  `Cursor<Vec<u8>>`, `null`, `repeat` · the pipe is the subject · a pipe or file
  standing in for bytes.
- **suite tools:** `Suite` / `LapSuite` · `tests/fixtures/suite/units-list.json`
  · the recording through production's parser · the contract · a fixture crate
  built per case; an argv-matched answer.
- **clock:** `batten_ambient::clock::Clock` (`ParseCache::with_clock`; the
  waits' free functions owed onto it) · — · `Clock::fake_at`, or an event the
  case controls · — · `sleep N`; a process-wide clock slot.
- **config and policy counts:** `ParseCache`, `Bundle` (AU26) · the committed
  config · the value's own counts · — · a process counter read as a delta.
- **MCP servers:** `mcp::dispatch` · `tests/fixtures/mcp/session-toolbox.yaml`,
  redacted · `mcp_served::Served` · the recorder · hand-typed JSON-RPC.

**The engine side holds the seam, so the case can use it:** a host read goes
through the run's `HostEnv` (`ParseCache::env`; clippy bans `std::env::var`/
`var_os`), and a child's environment takes the stated one (`exec::spawn_child`,
`capture::on_runtime`). `host::var` is the process's own, for a build script or
a recorder child.
A sealed scope removes each host variable BY NAME: after `env_clear()`, std's
`env_remove` deletes from the builder's map instead of recording a removal, so
`get_envs` loses the scrub and a re-applied override puts the variable back.

**Worked examples, ours** (this repository's idiom; none copied from a source):

```rust
// 1. Seam, in-memory double beside the real one, one contract case.
pub trait Store: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError>;
    fn put(&self, key: &str, value: &[u8]) -> Result<(), StoreError>;
}
pub struct OnDisk { root: PathBuf }                 // carried by the run
#[cfg(any(test, feature = "test-util"))]
#[derive(Default)]
pub struct InMemory { cells: Mutex<BTreeMap<String, Vec<u8>>> }
// contract: the same script of get/put against both, outputs compared;
// proof: `batten mutate cargo` over the change, every mutant caught

// 2. A count on the value the case owns, never `static PARSES: AtomicU32`.
pub struct Loader<'a> { files: &'a dyn Files, parses: Cell<u32> }

// 3. A fresh fixture over the recorded base, varied as a typed value.
let repo = RepoState { default_protected: true, ..recorded_repo() };
let files = Memory::seeded(&repo); // read-only base below, writable layer above

// 4. A spy only on a state-changing call; queries go to a fake.
struct Publishes(Mutex<Vec<(Ref, Sha)>>); // records publish(), answers Ok
```
