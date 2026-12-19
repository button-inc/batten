# Rust conventions

These load when you touch Rust; they do not need to be in context otherwise.

## Proudly found elsewhere: evidence before code

Before writing a pattern, double, fixture or helper, find what the ecosystem
already proved, and decide on evidence, never recall. This section keeps
breadcrumbs (concept and source) and THIS repository's decisions; the
evidence, numbers and quotations live on CLOUD-2904, in the two documents
"Rust testing doctrine — evidence and literature" (19 Dec 2026). A concept
already well known is named, not explained.

**Method.**

1. Read in this order: the dependency at its pinned version
   (`~/.cargo/registry/src`, docs.rs) and its companion crates; the Rust
   Project's books and the API Guidelines; maintained guideline sets
   (Microsoft Pragmatic Rust Guidelines, Comprehensive Rust, Effective Rust);
   recognised practitioners in their own canon (Fowler, Beck, Meszaros,
   Feathers, Freeman and Pryce, Winters; Gjengset, matklad, Tolnay,
   Palmieri); measured communities (Hacker News points and its threads as the
   practitioners' review of a source, the Rust forums' likes, r/rust scores,
   lobste.rs, This Week in Rust, blessed.rs, OpenAlex citations with
   `is_retracted: false`); published agent skills last, as leads.
2. A claim enters from tier 1–2 alone, or from two independent lower sources
   with at least one measured signal; conflicts are recorded both ways and
   settled by the higher tier or a measurement here.
3. Judge a crate on maintenance, relative adoption, licence (`deny.toml`),
   transitive cost (no tokio shipped), compio fit, and no unsafe mechanism.
4. A source that will not load is recovered, never dropped: the ladder, in order: a copy already held; public recordings (Internet Archive, Common Crawl); the origin; a browser; a reader service; the organisation's connectors; the owner; purchase last, counted as a failure. A paper is fetched by its DOI. A
   denial is temporary; absence from this agent's search is not absence. A
   rung this session cannot run is an open row on the ticket.
5. Licensed text supplied for reading stays in the scratchpad; only claims in
   our words are committed.
6. Owed (AU33): a `research:crate` task, and a gate that fails when a version
   below no longer matches `Cargo.lock`.

**Read at the pinned versions (19 Dec 2026).** `compio` 0.19.2 ships
`#[compio::test]` behind `macros` — not enabled, owed. `redb` 5.0.0
`InMemoryBackend` — used. `vfs` 0.13.0 `MemoryFS`/`OverlayFS` — used; its
`test_vfs!` suite is not re-run (vfs runs it on both; our contract is our
wrapper's). `hyper` 1.13.0 ships nothing for tests — hence httpmock. `gix` →
`gix-testtools`, `rustls` → `rcgen` — used. `serde_test`, `snapbox`/`trycmd`,
`futures-test` — candidates for the slice that needs them. Not yet read:
`regorus`, `toml`/`toml_edit`, `jsonschema`, `schemars`, `json5`,
`yaml-rust2`, `struson`, `ignore`/`globset`, `tar`/`zip`, `sysinfo`, `nix`,
`rustix`, `signal-hook`, `etcetera`, `ra_ap_syntax`, `syn`, `object`, the rest
of `compio-*`.

**Decisions by pattern** (a crate named elsewhere in this file and not here is
a candidate):

| Pattern                       | Here                                                                                                                                                                                               |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Double over a seam            | the seam's own in-memory implementation, recording what it was asked, proven by contract; `mockall` only where none is feasible or the interaction is the behaviour (`autospy` rejected: adoption) |
| Async case                    | `#[compio::test]` (owed)                                                                                                                                                                           |
| Fixtures, parameterised cases | `rstest` — candidate until its slice                                                                                                                                                               |
| Snapshot                      | `insta`, only where rendered output IS the specification; `INSTA_UPDATE=no` in CI                                                                                                                  |
| Property, state machine       | `proptest`; `proptest-state-machine` candidate                                                                                                                                                     |
| Fuzzing                       | `libfuzzer-sys` + `arbitrary` (`fuzz/`)                                                                                                                                                            |
| Compile-fail gate             | `trybuild` (owed, AU32)                                                                                                                                                                            |
| HTTP record and replay        | `httpmock`, admitted test-only with its tokio; not revisited                                                                                                                                       |
| Filesystem                    | `vfs` for the seam; `tempfile` where real disk is the subject                                                                                                                                      |
| Process boundary              | `assert_cmd` + `predicates`, judged in that slice                                                                                                                                                  |
| Clock, environment            | values on the run; `mock_instant` judged in the clock slice                                                                                                                                        |
| Mutation adequacy             | cargo-mutants (coverage is a pointer, never a target)                                                                                                                                              |

**Settled here, against a source:** the pyramid's ratios (Google 80/15/5,
Cohn, Vocke) bring no Rust evidence, so the trophy stands; Fowler's flaky-test
quarantine — never, a flake is a defect; wall-clock bounds on deadlock tests
(Async Rust ch. 11) — time is an event the case controls; relying on nextest's
process per test for isolation (r/rust, its author) — a case passes under
nextest AND `cargo test` threads, since batten runs verbs in process; doc tests
— this repository refuses runnable doctests (CLOUD-813), a local decision;
coverage gates — not adopted.

## Testing: the trophy, on Rust's layers

Breadcrumbs: Dodds, "The Testing Trophy"; Rust Book ch. 11.3; Meszaros's
double names (dummy, stub, spy, mock, fake); verified fakes and contract
tests (Fowler, Hynek "Don't mock what you don't own"); fresh fixture;
parse-don't-validate (King); typestate (Cliffle); sans-IO (Firezone); time
passed in; instance-held test bookkeeping (Gjengset ch. 6); arrange-act-assert.

- **Static base:** a rule a type or lint can hold is never a test (Rust API
  Guidelines type-safety and future-proofing items; newtypes, sealed traits,
  private fields). In force: `unsafe_code = "forbid"`, clippy pedantic under
  `-D warnings`, `disallowed-methods`/`-types`, `cargo-deny`,
  `cargo-semver-checks`. Owed (AU32): `trybuild`, `wildcard_enum_match_arm`,
  `const` assertions — each read before relied on.
- **Unit:** `#[cfg(test)]` beside the code for private decisions without
  their I/O (`markers::scannable`); invariants as `proptest` properties.
- **Integration, the largest layer:** `tests/it/`, one binary, the PUBLIC
  interface in process. Our own code runs for real together; every external
  boundary is its verified double, never the real system — a middle case that
  reaches a real boundary is a defect.
- **End-to-end, thin:** the binary only where the process boundary is the
  subject (`// PROCESS-BOUNDARY: <reason>`, counted by
  `binary_spawn_ratchet`); the real external system only in a recorder.
- **Test values are typed:** a recording is parsed by production's own parser
  into the interface's type, and a case varies it in the type system (struct
  update, builder, `proptest` strategy) — never a hand-edited copy of bytes.
- **Each case owns a fresh fixture**, and its bookkeeping lives on the value it
  owns (`ParseCache`, `Bundle::descriptions`), never in a process static; a
  recording on disk is shared only read-only.
- **A slow or red case is fixed by its fixture:** name its subject, route
  everything else through the seams, keep a real process only where the
  process is the subject. Never cache a real run, write a shell fixture
  script, match argv strings or raise a timeout. 10 ms is the target nextest
  flags (`.config/nextest.toml`), not a per-case rule.

**Each external boundary is one thin vertical slice**, finished — cases moved —
before the next starts:

1. **Seam** — a trait whose one real implementation the RUN carries
   (`Entry::with_suite`, `with_forge`, `with_files`, `with_parse_cache`);
   never a process slot or `thread_local!`.
2. **Recorded base** — an `#[ignore]` recorder captures the real system once
   under `tests/fixtures/<boundary>/`; re-recorded when the dependency moves.
3. **Factory** — each case gets the recording parsed to its type, plus typed
   overrides for the shapes e2e never reaches.
4. **Double** — what the dependency or its ecosystem ships, written here only
   with the reason at the code; the slice's task note records that search.
5. **Contract** — real and double over the recorded base, compared; shown red
   with a planted defect; listed in `binary_spawn_ratchet.rs` `FAKES`, with
   `RECORDINGS`, and `UNRECORDED` only shrinking.
6. **Gates, one per way it can regress** — the type system, clippy bans, the
   hook's rego refusal, a standing `[[codemod]]` recipe, the ratchets,
   cargo-mutants on seam and double, both runners, the case-shape gates
   (`wall_clock`, `silent_skip`, `cfg-gated-test`, `ambient_authority`), hk
   and `verify`.

Real examples in the tree, not invented ones:
`files::tests::the_memory_files_answer_what_the_disk_answers` (seam, double,
contract); `rest_contract::the_rest_fixture_answers_what_the_recorded_forge_answers`
(recording replayed through httpmock); `two_runs_at_once_each_drive_their_own_suite`
(per-run value); `ParseCache::at` and `Bundle::descriptions` (counts on the
instance).

The seam table (the "never" column is this repository's, measured on CLOUD-2904):

| Boundary                 | Seam on the run                                                                   | Recorded base                             | Double                                                              | Real only where                               | Never                                                        |
| ------------------------ | --------------------------------------------------------------------------------- | ----------------------------------------- | ------------------------------------------------------------------- | --------------------------------------------- | ------------------------------------------------------------ |
| filesystem               | `fsio::files::Files` (`Entry::with_files`)                                        | owed                                      | `vfs` `MemoryFS`; `Memory::seeded` = `OverlayFS` over the recording | git through gix, durability, spawned children | `std::fs` or `temp_dir()` in a case; a hand-rolled tree copy |
| engine                   | the library in process (`common::run_in`)                                         | —                                         | —                                                                   | the process boundary is the subject           | `common::batten()` for a lap the case does not kill          |
| host environment         | `host::with_env`, `lap_env` — owed onto the run                                   | per harness, owed                         | a stated `HostEnv`                                                  | —                                             | `std::env::set_var`; a process-wide slot                     |
| git                      | gix in process                                                                    | `gix-testtools` scripts, built once       | `git_cli`, `smart_http`                                             | the git CLI is the subject                    | `git add` + `git commit` per case                            |
| HTTP, forge              | `rest::Fixture` + `fetch::Answering`                                              | httpmock recordings per harness and route | httpmock playback                                                   | the recorder                                  | a hand-typed body; a hand-built TLS server                   |
| byte streams             | `exec` child output                                                               | owed                                      | compio's in-memory types                                            | the pipe is the subject                       | a pipe or file standing in for bytes                         |
| suite tools              | `Suite` / `LapSuite`                                                              | `tests/fixtures/suite/units-list.json`    | the recording, through production's parser                          | the contract                                  | a fixture crate built per case; an argv-matched answer       |
| clock                    | `clock` slot — owed onto the run (process-wide, `batten-ambient/src/clock.rs:95`) | —                                         | `clock_fake`, or an event the case controls                         | —                                             | `sleep N`; a process-wide clock slot                         |
| config and policy counts | `ParseCache`, `Bundle` (AU26)                                                     | the committed config                      | the value's own counts                                              | —                                             | a process counter read as a delta                            |
| MCP servers              | `mcp::dispatch`                                                                   | owed                                      | stand-ins, owed a contract                                          | —                                             | hand-typed JSON-RPC                                          |

**The engine side holds the seam, so the case can use it:** a host read goes
through `host::var` (clippy bans `std::env::var`/`var_os`), and a child's
environment takes the stated scope (`exec::spawn_child`,
`capture::on_runtime`), so what a case states reaches what the engine spawns.

- Keep `main` thin: logic in the library (`lib.rs` + modules) so it's testable.
  The binary only parses args, calls `run`, and maps the result to an exit status.
- Library code obeys the workspace lints: no `unwrap`/`expect`/`panic` on
  reachable paths, no stray `print*!` (the binary boundary is the one sanctioned
  place to write stderr), `unsafe` forbidden.
- Every behavioral change ships with a test, and a test must be **shown able to
  fail**: where the environment cannot produce the failing condition — this
  sandbox runs as root, so permission bits never bite — extract the decision and
  test it directly (`markers::scannable`) rather than asserting a conclusion over
  a precondition that was never created. A test that still depends on such a
  condition asserts its own premise before its conclusion; `tests/primitives.rs`'s
  `every_permission_drop_asserts_its_own_premise` is the gate (CLOUD-249).
- **A platform split inside a case is `cfg!`, never `#[cfg]` over it**, and
  `cfg-gated-test` is the gate rather than this bullet. An attribute deletes the
  case on every other target, so `cross-check` type-checks only the arm the local
  host admits and the next edit to the other one is discovered by CI; `cfg!` keeps
  both compiled and states the off-platform contract where a reader sees it.
  Measured on CLOUD-1148: `scratch.rs`'s reaper case asserted collection
  unconditionally, the `windows` job reddened alone, and the first fix put
  `#[cfg(unix)]` over it — which turned the leg green while leaving one arm never
  compiled where it is authored.
  The rule is a RATCHET over the diff, not a state check: a case whose SUBJECT
  does not exist off the platform is a different thing, ~40 of those are in this
  tree, and the class declares an `override` route whose precondition is exactly
  that — the case reaches a symbol the other target does not have, so a `cfg!` arm
  would not type-check. Red is not the precondition.
- **Time is an input to a case, never what it asserts**, and `wall_clock.rs` is
  the gate. A bound the case imposes and a deadline its poll gives up at are
  inputs. A ceiling or floor on elapsed time is an assertion about the scheduler,
  so assert the outcome it stands in for: the kill line, the recorded escalation,
  or the timeout the code names. Measured on CLOUD-2059: eight clock assertions
  were replaced by their records, and one had been vacuous. Its group emptied on
  its own inside the ceiling, so it passed with no escalation at all.
- **A missing tool is a failure, and a missing subject is a `cfg!` arm.**
  `silent_skip.rs` is the gate: no case returns before it asserts unless an
  `if cfg!(…)` holds the `return`. A case that probes for a tool and returns
  when it finds none passes, so the leg that lacks the tool reports coverage it
  does not have. A pinned tool is `common::require_tool`, which fails when the
  tool does not resolve. Measured on CLOUD-2059: 37 such cases, including every
  `pkl` case on the three legs that never installed `pkl`. A deliberate skip is
  `#[ignore]` in whatever form, and `test skip refused` counts every form.
- **Flakes are fixed, never retried.** `suite retry refused` in
  `policy/nextest-slow.rego` refuses `retries` in the runner config. An
  override that schedules one case apart (`threads-required`, `test-group`)
  owes a tracker row directly above it, as a slow-timeout override does.
- Branch on the named `ExitCode` variants in `crates/batten-base/src/exit.rs`, never
  integer literals. One table, no per-verb exception: `2` is the policy verdict
  everywhere — a `check` violation and a `hook` deny alike — and `1`/`3` are the
  only codes a Batten failure produces, so no failure path can block a call.

## The spawn census: on a deny, resolve names — never grep

`clippy::disallowed_types` refuses `std::process::Command`, and each site carries
its verdict in the `#[expect(..., reason = "...")]` on the line it describes.
There is no census table and no count to maintain: `#[expect]` rather than
`#[allow]` means a **deleted** spawn with a stale annotation is red too, so the
inventory self-cleans in both directions (CLOUD-743, the mechanism CLOUD-320
shipped without). **A new spawn is refused**: `spawn add other` denies any
escape added under `crates/batten/src` against `origin/main`, with no override
route. The annotation records why an EXISTING site stays; it never admits one —
an author writing their own reason is the judged party answering the gate. A
spawn the crate can replace in process is a defect, not an inventory row
(CLOUD-2255 removed `sed` and `git` from the mutation runner on that ground).

**MUTATION OF RUST IS CARGO-MUTANTS, AND ONLY CARGO-MUTANTS** (CLOUD-2253). No
`#MUTANT` row ever mutates a Rust source, and none is written to: the only
`#MUTANT` text in a `.rs` file is fixture data inside the row runner's own
tests (`tests/it/mutate.rs`), describing toy rego, shell and TOML sources.
`MUTANT_RUNNERS` hands every Rust source to cargo-mutants, and
`mutation_markers.rs` refuses a hand-rolled Rust marker at build time. A row is the
non-Rust fallback, for the rego, YAML and TOML sources cargo-mutants cannot
mutate (`rules/policy-modules.md`). Read <https://mutants.rs/> before changing
how it runs.

**On a deny, find the related sites with Serena's `find_referencing_symbols` over
`std::process::Command` — not `grep`.** rust-analyzer is live here and does true
name resolution; a string scan does not. That is not a preference: `surface.rs`
imports `clap::Command` bare, so the token names two different types in this
crate. Counting the sites with `grep` gave 14; a syntax-only matcher gives 11,
because a call expression looks the same whichever type it names. The answer is
neither, and reaching for a scanner is what produced both of the wrong turns
CLOUD-743 records. This is the one case, not the general rule: which instrument
answers which class of whole-tree question is `rules/scanning.md`. The
same applies to reading a deny message that
points at somebody else's remedy (CLOUD-437).

## Governing principles: lazy evaluation everywhere, async stream processing

**The owner's ruling (2026-12-12), and it outranks every "stays" verdict below.**
Two principles govern the engine:

- **Lazy evaluation everywhere.** Nothing is computed until something reads it,
  and nothing is computed twice in one call. A fact, a projection, a render or
  a parse is acquired on first read and shared through the call. No
  per-thread content cache stands in for passing the one value down.
- **100% async stream processing, on one IO stack: compio** (CLOUD-3135,
  superseding CLOUD-2692's split by IO class). Input is consumed as a stream,
  not read whole — a file, a pipe and a response body alike; a body is never
  collected to a `Vec` before its consumer reads it. Concurrency is async
  tasks, not a thread per pipe. Files, children and the network run on compio
  (io_uring on Linux with a polling fallback, IOCP on Windows, a pool on
  macOS): the socket, the CONNECT tunnel and the TLS session are tasks of the
  call's runtime, hyper riding them through `cyper-core`'s adapter. **Tokio
  is refused**: `tests/ambient_authority.rs` keeps it, `hyper-util`,
  `hyper-rustls` and `tokio-rustls` out of the shipped closure, so a second
  IO stack is a red gate, not a review comment.
- **A thread has two owners and no other home (CLOUD-3135), and clippy bans
  every spelling** (`thread::spawn`, `thread::scope`, `Builder::spawn`,
  `Builder::spawn_scoped`). A wait — on a child, a pipe, a file, a pidfd, a
  clock — is a task on `batten_fsio::stream::runtime()`, bounded by
  `pr_watch::clock::within`, and a watcher of a child is a future `capture::drive`
  polls beside it (`Watching`). Compute is `batten_fsio::stream::fan_out` /
  `fan_out_arriving`; work no caller waits on is `stream::off_clock`, the
  runtime's own blocking pool. A process-lifetime watch (a parent, an owner, a
  starter) is `exec::lifeline`, one listener over every pidfd; a background
  pass beside a synchronous caller is `exec::Coalesced`. Only those sites carry
  an `#[expect]` naming their owner; any other names the conversion it owes.
  A case whose SUBJECT is threads — racing creators of one file, a second
  thread waiting on a held lock — keeps them, with the `#[expect]` on its
  function saying so; a case that spawns a thread to get something else done
  has missed its seam.

The table below records CLOUD-747's older verdicts: "threads stay, async confined
to the network row" because "nothing measured asks otherwise". **Those verdicts
are superseded.** Each row there now owes its conversion. A "stays" verdict
needs a measured reason the principle cannot hold. "Nothing asks otherwise" is
no longer a reason. **Measured violations at `90cfa3e69` (CLOUD-2904):** eager
all-facts projection at `hook.rs:9800` and `rules.rs:5655`; eager fact
acquisition in `Facts`; `program_reach` recomputed five times per call; 627
whole-file reads in 103 files, with CLOUD-1525's `disallowed-methods` ban never
landed; `async fn` in 5 files. **The gate is five `batten.toml` ratchet rows**
against `origin/main`, judged at the call and in `enforce-tree`: `source read
ahead` (`read_to_string(`, `read_to_end(`, `.lines().collect`, `fsio` included), `path read ahead`
(`fs::read(` and `fsio::read(`), `fact read loose` (`in Fact::ALL`), `spawn
add ahead` (`thread::spawn(`, `thread::scope(`) and `input bind ahead`
(`thread_local!`: a thread-scoped seam is ambient state, and wrong once an async
task resumes on another thread). A count may only fall. The `fsio` migration is
neutral to them; a new whole-file read, eager projection, thread or thread-scoped
value is a rise. The rows that bring each count down are CLOUD-1525 (reads),
CLOUD-3134 (fact acquisition) and CLOUD-3135 (threads and thread-scoped seams). A whole-tree count is a gate, never a test case (the 10 ms
trophy). A groom checks each row against these
principles (`skills/groom/SKILL.md`, check 8).

## Concurrency posture — one authority, a verdict per row

CLOUD-747. This stance was re-derived independently in five places, each with its
own local reason and none pointing at the others; two of them argued partly on
**dependency cost**, a premise that dies the moment CLOUD-745 vendors an HTTP
client. This section is the one authority — the five sites cite it now instead of
each re-deriving it, and that consolidation is the deliverable.

Concurrency here is **OS threads**, and that is a statement about the crate's own
work rather than about the whole closure. **The sentence that used to follow it —
"`tokio` appears nowhere in `Cargo.lock`, and there is no `async fn` and no
`.await`" — went false when CLOUD-745 vendored hyper, and is corrected rather than
quietly dropped**: `tokio` is a declared dependency, `fetch.rs` is `async`
throughout, and the runtime it builds is bounded by the row below rather than by
its absence. `tests/ambient_authority.rs` is the gate on which clients may be in
the closure at all, and `clippy.toml` on the runtime's shape; neither is this
paragraph.

| Row                                    | Today                          | Verdict                                                      |
| -------------------------------------- | ------------------------------ | ------------------------------------------------------------ |
| `exec.rs` drain threads (one per pipe) | OS threads                     | **stays, because nothing measured asks otherwise**           |
| `exec.rs --jobs` bundle                | `std::thread::scope`, in waves | **stays, because nothing measured asks otherwise**           |
| the `ignore` tree walk                 | serial                         | **stays, because nothing measured asks otherwise**           |
| `capture`/`journal` lock               | std `File` advisory            | **stays**, on a reason that outlives the dependency premise  |
| `batten hook` runtime                  | none                           | **at most one, and never multi-thread**                      |
| mediated-call fact PROJECTION          | eager: every fact, every call  | **owed lazy, keyed by the module's `reads` (CLOUD-2904)**    |
| tree-surface fact ACQUISITION          | shared, resolved once per run  | **stays serial — measured at ~5.4 µs per declared document** |

**Both conditional rows have now been met, and by different measurements.**
Projection was CLOUD-834's, below; acquisition was CLOUD-935's, further down. The
two are stated separately on purpose — collapsing them is the exact error the
section after next records, where a verdict about projection was read as a claim
about resolution in general. CLOUD-834's row read
_"stays serial until the document is wide"_, and CLOUD-834 widened it: the policy
input carries the whole `Surface::Hook` fact set — receipts, keys, stop, waivers,
agent-sourced records — instead of four envelope fields. CLOUD-834's own body
predicted this needed a tokio runtime, on the premise that a wide document is
unaffordable resolved serially. **Measured, that premise is false**, because the
premise mistook _projection_ for _acquisition_: those facts were already resolved
at the boundary for the typed rule table, so widening the document serializes
what is in hand and acquires nothing. `perf-pair` against the merge base, one
machine, back to back:

| path          | base   | head   | ratio |
| ------------- | ------ | ------ | ----- |
| `noop`        | 3.0 ms | 2.9 ms | 0.990 |
| `passthrough` | 2.8 ms | 2.8 ms | 1.030 |
| `check`       | 3.7 ms | 3.7 ms | 0.999 |
| `hook`        | 3.3 ms | 3.4 ms | 1.027 |
| `wired`       | 7.6 ms | 7.5 ms | 0.985 |

Every path inside the 0.966–1.102 spread a null comparison of one identical
binary produces, and `passthrough` still sits **below** `noop` — the reading the
section below calls load-bearing, and the one a wide document was supposed to
destroy. So that verdict stands: **no runtime was bought, `tokio` stays absent
from `Cargo.lock`, and `ambient_authority.rs`'s `AMBIENT_CRATES` is untouched.**

**AND ITS SCOPE IS THE MEDIATED PATH'S PROJECTION, WHICH IS NOT THE WHOLE
QUESTION** (CLOUD-850). The table above measures `batten hook` — a wide document
built from facts the boundary had ALREADY RESOLVED for the typed rule table.
CLOUD-834's own closing line says so: _"To move it now, bring a number showing
resolution — not projection — is the cost."_ It was then written into this table
as an unconditional verdict, which reads as a claim about fact resolution in
general and is not one.

Tree-surface **acquisition** is the other half, and #620 measured nothing about
it: a migrated gate must CAUSE a file to be opened, because the bash task it
replaces opened it. Its scale is different too — 82 gates, 27 of which open more
than five files, on `Surface::Check`, which `perf-assert` deliberately budgets no
ceiling for. That row was stated separately and conditionally, and **CLOUD-935
has now met the condition CLOUD-834 named**: a number about acquisition rather
than about projection.

`mise run acquisition-bench`, this container, 100 runs per arm. ONE rule, ONE
module, and only the row's `documents` array grows — a rule per document would
have added a bundle, a module compile and an evaluation at every step, so the
curve would price four things and get reported as one.
`document_read_count.rs::one_row_declaring_n_paths_acquires_n_documents` pins
that the engine acquires once per declared path under exactly that shape, because
a sweep over a variable the engine ignored would still draw a tidy curve.

| declared documents | p50     | ratio to N=1 |
| ------------------ | ------- | ------------ |
| 1                  | 4.75 ms | —            |
| 16                 | 4.81 ms | 1.014        |
| 64                 | 5.17 ms | 1.088        |
| 256                | 6.12 ms | 1.289        |

The null is five identical pairs at N=256 and spreads **0.958–1.022**, so N=16 is
not distinguishable from noise, N=64 is barely outside it, and N=256 is real. The
term is linear and it is **~5.4 µs per declared document**.

**So the verdict is "stays serial", and now it says at what point it would stop
being true.** Against the ~5 ms process floor, acquisition needs roughly **900
declared documents** to double what `batten check` costs — and CLOUD-843's whole
campaign is 82 gates, of which 27 open more than five files, so a few hundred at
the end of it. Parallelising a 5.4 µs read would also have to buy back §6
byte-stability with a deterministic merge, which is the same bill the parallel
walker cannot pay. Bring a number over ~900 documents and this row moves.

`documents_acquired` is still the counter, and still for the reason it was: a
per-path read is well inside the noise of a process start, which is why the clock
arm has to reach 256 before it can see anything at all.

**The series stamp is `acquisition-wall-clock`, never `wall-clock`.** The
invocation series above and this one share a unit and nothing else, so a reader
plotting one stamp would put a 256-document sweep arm beside a `--help`
invocation and read the gap as a step change. `perf-record` takes the stamp from
`BENCH_METRIC`, and `crates/batten/tests/it/acquisition_metric.rs` asserts the task
sets it rather than trusting that it does.

**"Because nothing measured asks otherwise" is the literal wording, and it is the
point.** CLOUD-320's discipline is a verdict backed by a measurement rather than
an argument, and the failure it names is the next reader re-running an experiment
somebody already ran. To move one of those rows, bring a number.

### The measurements (this container, 2026-08-21)

`mise run perf`, 100 runs per path. The README publishes a series from a quieter
machine and those are the numbers to quote; these are ~2.5x slower across the
board, so read the **ratios and the headroom**, which hold in either reading.

| path                                            | p50      | p95      |
| ----------------------------------------------- | -------- | -------- |
| `noop` (process start, no config, no git)       | 5.08 ms  | 11.65 ms |
| `passthrough` (a call no rule selects)          | 4.41 ms  | 7.65 ms  |
| `check` (one-rule fixture repo)                 | 6.33 ms  | 16.55 ms |
| `hook`                                          | 8.93 ms  | 16.54 ms |
| `wired` (as `.claude/settings.json` invokes it) | 21.31 ms | 32.58 ms |

Plus one this repository's own tree, which is the reading the `ignore` row needs
and which `perf`'s fixture is too small to give: `batten check` over **654
tracked files** is **p50 8.67 ms, p95 12.6 ms** (hyperfine, 60 runs). Against the
5.08 ms floor, the whole of config load, trust resolution, the serial walk and
every static rule is **~3.6 ms** — on a 100 ms budget. The parallel walker would
have to buy back §6 byte-stability with a deterministic merge, and there is
nothing here for it to buy that back **with**.

`passthrough` sitting **below** `noop` is the other load-bearing reading: a call
no row selects for does less work than `--help`. That is not an accident, it is
the design — `required_checks_for` narrows to declared rows, `key_base_for` to
`requires_key` rows, an empty waiver table skips the clock, and `stop_facts` runs
only on the Stop event. **There is no serial fan-out on the mediated path to
parallelise**, which is why that row's verdict is "stays" rather than a refusal
of concurrency.

### `batten hook` builds at most one runtime, and never a multi-thread one

The blanket "builds no runtime" is retired, because it **collapsed two very
different answers** and the cheaper one is the one the fact model needs. Measured
out of tree (a scratch crate whose only dependency is tokio, so measuring this
did not vendor the thing being decided; hyperfine, 200 runs, against a floor arm
that constructs nothing):

| arm                  | p50     | p95     | over the floor (p50) |
| -------------------- | ------- | ------- | -------------------- |
| no runtime           | 2.01 ms | 3.24 ms | —                    |
| `new_current_thread` | 2.15 ms | 3.96 ms | **+0.14 ms**         |
| `new_multi_thread`   | 3.69 ms | 7.80 ms | **+1.68 ms**         |

A current-thread runtime is **noise** against the 100 ms ceiling. The
multi-thread arm's overhead is **twelve times** that — worse again at the tail,
and it grows a worker per core, for a workload that is one call's IO where there
is nothing to steal. So the bound is the shape, not the abstinence: **at most one
runtime per invocation, current-thread**. That is what CLOUD-757's `Surface` axis
should cite as the where-resolved boundary; it is a statement about the runtime's
shape, never about what a fact costs.

Both halves ship with a mechanism rather than as a sentence here (non-negotiable
rule 2): `clippy.toml` bans `tokio::signal::*` — signals stay `signal-hook`'s one
registry, so both ends of the pgroup protocol share semantics — and
`tokio::runtime::Builder::new_multi_thread`. Both are **inert today**, because
tokio resolves to nothing, and both go live the day an HTTP client arrives, which
is the day somebody would otherwise have had to remember them.

### Concurrency must not cost byte-stability

If the mediated fact set ever does resolve concurrently — the open row, which
CLOUD-834 is the consumer for — findings stay byte-stable under `-J`. That means
a deterministic merge over concurrently-resolved facts, which is the same
obligation the parallel walker carries and the same one that keeps it unbought.
Assert it with a counter and a repeat-run comparison, never with wall clock: a
timing assertion discriminates nothing here.

### The lock stays an OS advisory lock (std `File::try_lock`, ex-`fs4`), on the reason that survives

An OS advisory lock is **released by the kernel when its holder dies**. No
in-process primitive offers that, so a supervisor `SIGKILL`ed mid-write leaves a
reader a defined prefix instead of a lock nobody can release. That argument never
depended on the dependency count, which is why the conclusion is unchanged while
two of the comments stating it were not.

## Layout

The per-module map — every `src/*.rs` file, what it owns, and where its
rationale doc comment lives — is `mem:engineering/module-map`, kept current instead of a tree
restated here.
