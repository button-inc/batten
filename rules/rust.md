# Rust conventions

These load when you touch Rust; they do not need to be in context otherwise.

## Proudly found elsewhere: evidence before code

Decide on evidence, never recall: before a pattern, double, fixture or helper,
find what is already proven. This file is complete for deciding — what a
reader of the Rust literature already knows is named in a line; what only this
repository measured or read is stated here in full, because a rule whose reason
lives elsewhere is one the next session argues itself out of.

**Three questions, three kinds of source — never one standing in for another.**

- **What to build (the principle):** proven, language-agnostic engineering —
  the recognised practitioners' canon and peer-reviewed work (King, Minsky,
  Fowler, Beck, Meszaros, Feathers, Freeman and Pryce, Winters). The best
  inspiration is not tied to a language.
- **How to build it in Rust (the implementation):** grounded Rust expertise —
  the Rust Project's books, the API Guidelines, Effective Rust, Rust for
  Rustaceans, Programming Rust, and recognised Rust practitioners (Gjengset,
  matklad, Tolnay, Palmieri, Biffle). A principle reaches code through these,
  never through a guess at how Rust "probably" does it.
- **What to depend on, and how to use it:** choose great dependencies (point 4)
  and read each at its pin for its own API and what it ships for testing. A
  dependency's internals show how its authors solved their problem; they are
  never evidence for a principle or a pattern, and copying them is cargo cult.

**Method.**

1. **Source tiers, the higher settling a conflict within a question:** (1) the
   dependency at its pinned version, for how to use THAT dependency only —
   `~/.cargo/registry/src/*/<crate>-<ver>/`, docs.rs, and its companion crates
   (gix → `gix-testtools`, rustls → `rcgen`, serde → `serde_test`); (2) the
   Rust Project's books and the API Guidelines; (3) maintained guideline
   sets (Microsoft Pragmatic Rust Guidelines `agents/all.txt`; Comprehensive
   Rust; Effective Rust); (4) measured
   communities and literature, each counted only with its signal recorded —
   recognised practitioners read in their own canon (Fowler, Beck, Meszaros,
   Feathers, Freeman and Pryce, Winters; Gjengset, matklad, Tolnay, Palmieri),
   OpenAlex citations with `is_retracted: false`, books by publisher and
   independent review, Hacker News, the Rust forums' likes, r/rust scores,
   lobste.rs, This Week in Rust picks, blessed.rs, RFC acceptance, conference
   acceptance; (5) published agent skills — leads; (6) unmeasured posts — leads.
2. **Hacker News has two roles:** a signal (Algolia,
   `numericFilters=points>100`), and the practitioners' review of every tier
   2–5 source relied on — looked up by its URL (`restrictSearchableAttributes=url`)
   and title, its threads read, what was confirmed, disputed and pointed to
   recorded. A disputed point becomes a conflict row. A Rust question starts at
   the Rust venues `rust-lang.org/community` names, then general ones.
3. **Corroboration:** tier 1–2 alone; otherwise two independent tier 3–5
   sources, one with a tier 3–4 signal. One skill, one post, or recall is a
   hypothesis.
4. **A crate is judged on:** a release in the last 12 months; 90-day downloads
   RELATIVE to its alternatives (crates.io API, one request a second, generic
   User-Agent); licence (`deny.toml`); `cargo tree -e normal` (no tokio shipped;
   a test-only dependency stated as one); compio fit (async without a runtime);
   no unsafe mechanism (the workspace forbids `unsafe`). A candidate failing one
   is recorded with the criterion. **Download counts judge a crate, never a
   pattern.** A pattern is proven by its principle's sources and its Rust
   implementation's sources (the three questions above); a popular crate, or a
   dependency's internals, that implements a pattern is evidence only for
   adopting that crate.
5. **A source that will not load is recovered, never dropped.** A denial is
   temporary; agents run on least privilege; absence from this agent's search is
   not absence — the organisation holds licences, connectors and assets no
   session sees. The ladder, in order: a copy already held; public recordings
   (Internet Archive, Common Crawl); the origin; a browser; a reader service;
   the organisation's connectors; the owner; purchase last, counted as a
   failure. A paper is fetched by its DOI. A parse finding nothing is this
   session's defect first. A rung this session cannot run is an open row on the
   ticket.
   Routes from this container: Reddit through the Pullpush archive or old-site
   RSS (its JSON API and the fetch agent are refused); the Rust Discourse
   through `/search.json?q=… order:likes`; repositories outside the session
   through the git proxy; lib.rs refuses.
6. **Licensed text supplied for reading stays in the scratchpad**; only claims
   in our words are committed.
7. **Keeping current:** a tabled crate whose version moves in `Cargo.lock` is
   re-read; a guideline set when its changelog moves; each boundary slice opens
   with this search and extends the tables. Owed (AU33): a `research:crate`
   task and a gate comparing tabled versions with `Cargo.lock`.

**Read at the pinned versions:** `compio` 0.19.2 ships
`#[compio::test]` behind `macros` — not enabled, owed. `redb` 5.0.0
`InMemoryBackend` — used by the in-memory unit store. `vfs` 0.13.0
`MemoryFS`/`OverlayFS` — used; its `test_vfs!` (feature `export-test-macros`)
is NOT re-run: vfs runs it on both itself (`impls/memory.rs:353`,
`impls/overlay.rs:204`/`381`) and it checks `vfs::FileSystem`, not our
`files::Files` — our contract case is our wrapper's conformance. `hyper` 1.13.0
ships nothing public for tests (its `mod mock` is private) — hence httpmock.
`gix-testtools`, `rcgen` — used. `serde_test` 1.0.177, `snapbox`/`trycmd` 1.2,
`futures-test` (companion of `futures-util` 0.3.34, already built) —
candidates for the slice that needs them. Not yet read: `regorus`,
`toml`/`toml_edit`, `jsonschema`, `schemars`, `json5`, `yaml-rust2`, `struson`,
`ignore`/`globset`, `tar`/`zip`, `sysinfo`, `nix`, `rustix`, `signal-hook`,
`etcetera`, `ra_ap_syntax`, `syn`, `object`, the other `compio-*`.

**Decisions by pattern** (version and 90-day downloads as read from crates.io).
A crate named elsewhere in this file and not here is a candidate:

| Pattern                       | Here                                                                                                                                                                                                                                                                                                                                                                                   | Rejected, and why                                                                                                                                                                                                               |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Double over a seam            | FIRST the seam's own in-memory implementation, recording what it was asked, proven by contract. Only where none is feasible, or the interaction IS the behaviour: `mockall` 0.15.0 (39.5M; no runtime; native `async fn` in traits per its docs — a skill claiming it needs `#[async_trait]` is wrong). A spy = an expectation whose `returning`/`withf` closure records its arguments | `autospy` 1.6.1 (838 — adoption); `unimock` 0.6.8 (54k, optional tokio); `faux` (its docs: "liberal use of unsafe"); `mry` 0.17 (13k, "still being developed"); `mocktopus` (nightly, 2022); `double`, `mockers` (unmaintained) |
| Async case                    | `#[compio::test]` (`compio-macros` 0.2.2, 219k) — owed                                                                                                                                                                                                                                                                                                                                 | any tokio or async-std attribute                                                                                                                                                                                                |
| Fixtures, parameterised cases | `rstest` 0.29.1 (48.3M; runtime-agnostic: an attribute whose path ends in `test` is the test attribute; `#[once]` is never dropped and not async — no per-case state in it) — candidate until its slice                                                                                                                                                                                | `test-case` 3.4.1 (15.3M, no fixtures); `test-strategy` 0.4.5                                                                                                                                                                   |
| Snapshot                      | `insta` 1.49.0 (50.7M), only where rendered output IS the specification or for a recording; `INSTA_UPDATE=no` in the lap                                                                                                                                                                                                                                                               | pinning whatever the code emits; `expect-test` 1.5.1 (11.5M); `snapbox` 1.2.2                                                                                                                                                   |
| Property, state machine       | `proptest` 1.12.0 (104M), regressions committed; `proptest-state-machine` candidate for the step graph and the store                                                                                                                                                                                                                                                                   | `quickcheck` 1.1.0; `bolero` 0.13.7                                                                                                                                                                                             |
| Fuzzing                       | `libfuzzer-sys` 0.4.13 + `arbitrary` 1.5.0 (`fuzz/`)                                                                                                                                                                                                                                                                                                                                   | `afl` 0.19.2 (0.6M)                                                                                                                                                                                                             |
| Compile-fail gate             | `trybuild` 1.0.128 (23.8M) — owed (AU32)                                                                                                                                                                                                                                                                                                                                               | `compile_fail` doctests (pass on any error — Gjengset); `ui_test` 0.30.7                                                                                                                                                        |
| HTTP record and replay        | `httpmock` 0.9.0 (6.9M), admitted test-only with its tokio; not revisited without new evidence                                                                                                                                                                                                                                                                                         | `wiremock` 0.6.5 (46.1M, last release 2025-08), `mockito` 1.7.2 — all three tokio; no compio-native recorder exists (~250 compio crates searched; `cyper`, `easyhttpmock-vetis-compio` are not recorders)                       |
| Filesystem                    | `vfs` `MemoryFS`/`OverlayFS` (1.5M, runtimes off) for the seam; `tempfile` 3.27.0 (323M) where real disk is the subject                                                                                                                                                                                                                                                                | a hand-rolled tree copy; `assert_fs` 1.1.4 — judged in its slice                                                                                                                                                                |
| Process boundary              | `assert_cmd` 2.2.2 + `predicates` 3.1.4 — judged in that slice                                                                                                                                                                                                                                                                                                                         | `trycmd` 1.2.1                                                                                                                                                                                                                  |
| Environment                   | a value on the run                                                                                                                                                                                                                                                                                                                                                                     | `temp-env` 0.3.6 (last release 2023-09; mutates the process environment); `serial_test` (isolation by locking — refused)                                                                                                        |
| Clock                         | a value on the run; `mock_instant` 0.6.1 (5.7M) judged in the clock slice                                                                                                                                                                                                                                                                                                              | `fake-clock` 0.3.1 (2020)                                                                                                                                                                                                       |
| Concurrency model checking    | only where a primitive of our own is the subject                                                                                                                                                                                                                                                                                                                                       | `loom` models `std` threads, not compio tasks; `shuttle`                                                                                                                                                                        |
| Adequacy                      | cargo-mutants; coverage is a pointer, never a target                                                                                                                                                                                                                                                                                                                                   | coverage-percentage gates                                                                                                                                                                                                       |

**One IO stack, compio.** The network is hyper's `client::conn` over
`cyper-core`'s adapter with rustls through `compio::tls`. No second runtime or
IO stack ships: the tokio CRATE does, as library code (hyper's `sync`
channels, non-optional; h2's `io-util` traits), and every tokio feature that
is a runtime or reaches the OS is refused over the resolved shipped graph
(`deny-shipped.toml`, step `deny-shipped`). The protocol is negotiated per
environment, never fitted to one: HTTP/2 by ALPN, HTTP/1.1 last; HTTP/3 on
compio's own QUIC (`compio` features `quic`, `h3`) where a direct path
allows — QUIC cannot cross an HTTP CONNECT proxy. Either newer protocol pays
only with connection reuse, which `fetch.rs` does not yet do. `cyper`'s own client is out: its
`rustls` feature forces `rustls-platform-verifier`, which brings
`security-framework` on macOS (CLOUD-745). A fake is proven against the real
system's own recorded answer, never against another fake. httpmock's upstream
client cannot chain through the agent proxy (0.9 `server/builder.rs:311`), so
batten's live client records through it, authenticated (every GitHub request
is), and httpmock replays to the unchanged client. Recordings live per harness
and route: `tests/fixtures/forge/<harness>/<route>/<status>.yaml`.

**Settled here, against a source** (both sides kept so the next reader does not
reopen them):

- **The trophy stands.** The pyramid sources (Google's ~80/15/5, Vocke's
  Practical Test Pyramid, Cohn) are language-neutral and count by unit size;
  none brings Rust evidence. The Rust sources keep our code running together
  through the public API: matklad (one `tests/it/` binary; rust-analyzer's
  goto-definition test mocks nothing and runs in 4 ms), Palmieri (one
  integration binary), the Rust Book (`tests/` = the public API), Gjengset
  (doubles only at the boundary). Google's "unit" is sociable and
  single-process — its SIZE is small — which is what our in-process integration
  cases are. Overturning the trophy needs Rust evidence.
- **Flaky-test quarantine (Fowler):** never — a flake is a defect, fixed by its
  fixture; `suite retry refused` forbids retries.
- **Contract tests off the pipeline (Fowler):** ours replay committed recordings
  every lap; the live comparison is the recorder, run on purpose, whose diff is
  the periodic check.
- **Randomised tests are not regression tests (Fowler):** `proptest` replays
  committed failing seeds, and a property's find becomes a named case too.
- **Wall-clock deadlock bounds (Async Rust ch. 11, 5 s timeouts):** time is an
  event the case controls; a deadlock is a future polled by hand and still
  pending.
- **Mock time via thread-local runtime state (Ditto):** banned here; time is a
  stated value at the seam.
- **Process per test as the isolation (nextest's author: "the shared resource
  issue is moot"):** a process per test HIDES shared state, and batten runs
  verbs in process, two runs at once. A case passes under nextest and under
  `cargo test` threads.
- **Doc tests (Effective Rust, five skills):** this repository refuses runnable
  doctests (CLOUD-813) — nextest does not run them, so an unrun doctest reads as
  coverage.
- **Coverage gates (ECC 80%):** not adopted; cargo-mutants is the measure (Just
  2014, 802 citations: mutant detection correlates with real-fault detection
  independently of coverage; Petrović 2021, Google, ~15M mutants: developers
  shown mutants write better tests).
- **Slow tests opted out by a variable (matklad):** never; removed by fakes and
  flagged by nextest at the 10 ms target.
- **`#[cfg(test)]` banned from `src/` (one skill):** the higher tiers keep it.
- **Hand-written state machines everywhere (sans-IO):** adopted for logic over
  byte streams only; async already writes the sequential ones.
- **Parse, don't validate / typestate:** adopted as the default wherever the
  compiler can hold the rule (see "Compile time first"). Biffle's warning about
  states multiplying is answered with an enum of states carrying typed data,
  never with strings; only a fact the program cannot know until it runs ("not
  yet in the store") is checked at run time, and that check returns a proof
  value.
- **Microsoft's guidelines:** unreviewed by practitioners (HN 3 points, no
  forum thread, no TWIR pick) — a claim of theirs enters only with a second
  source. Effective Rust's panic-vs-`Result` advice is disputed on HN — not
  adopted alone. Agent skills generally: selection by blurb, skipped steps —
  tier 5.

## Compile time first: make the wrong program fail to build

**The principle (language-agnostic).** Make illegal states unrepresentable
(Minsky, "Effective ML": a tagged record of optional fields becomes one variant
per state, each carrying its own data). Parse, don't validate (King): check
input once, at the boundary, into a type that carries the proof; push the
burden of proof upward "as far as possible, but no further". A check whose
result can be dropped can be deleted without a type error — a validator
returning `()` is that check.

**Its Rust implementation, in this order** (API Guidelines C-VALIDATE ranks the
first two; the rest follow Effective Rust and Programming Rust):

1. **The type holds it.** An enum where there are alternatives (C-CUSTOM-TYPE,
   never `bool` or a sentinel — Effective Rust Item 1); a newtype with a
   private field and a `TryFrom` constructor where a primitive has a rule
   (C-NEWTYPE; Effective Rust Items 5–6; Programming Rust ch. 9 and 22's
   module-guarded newtype). A comment saying when a field is valid is the
   sign the type is missing (Effective Rust Item 1).
2. **The order is a type (typestate).** Where our own code fixes the order of
   operations, the step is a type parameter and each transition consumes
   `self` (Biffle; Hobden; Teller): a skipped or repeated step does not
   compile. States are sealed (C-SEALED); methods that do not change the state
   take `&mut self`; state data is held in the state, not in an `Option`.
3. **The match is exhaustive** over our own enums, no `_` (Minsky's "code for
   exhaustiveness"; Effective Rust Item 1; Programming Rust ch. 10): a new
   variant is a compile error at every site that must decide it.
4. **Only then a run-time check, and it returns a witness.** A fact the
   program cannot know until it runs (the store's contents, a remote's
   answer, a value only an integer range can describe) is checked once, and
   the check returns a value whose construction proves it (King; Crichton's
   witnesses). Run-time panics in production are for broken internal
   invariants only; errors from the environment are `Result` (Effective Rust
   Item 18; Programming Rust ch. 7), and hidden panics (`unwrap`, `expect`,
   `unreachable!`, indexing) are found by a gate, not by vigilance (Item 18).

**State machines: typestate where our code fixes the order, an enum where
the state is chosen at run time — strings never.** A typestate value cannot be
stored in a field and switched, or reassigned in a loop, without an enum
wrapper, and that wrapper cost about 50 lines for three states (Wuyts, "State
Machines" I–III); a parent holding a typestate machine needs the same wrapper
(Hobden). So: a lifecycle driven step by step by our code is typestate; a
state read back from a store, a receipt, a board, or decided by an outside
answer is an enum whose variants carry their own data, with transitions as
methods that return the next variant or an error. A run-time enum with only a
tag and checks in every method is the shape Hobden calls awful; a string tag
is worse than that.

**External strings are parsed at the edge, once** (King; Crichton: a separate
`parse` into an enum, never `match` on strings in the logic; Effective Rust
Item 5: `TryFrom`). An open set from outside keeps what it could not name in a
variant holding the original text, because a parser that discards what it
could not parse hides data (the recurring practitioner objection to King,
HN). Past the parser the program matches variants; wire formats keep their
text through `serde` renames on the enum.

**Inside provable correctness only.** `unsafe` is 0% of this codebase and
stays banned (`unsafe_code = "forbid"`). A pattern is adopted only where safe
Rust's own guarantees carry it; the conservative, provably correct form comes
first. Anything outside provable correctness — `unsafe`, a transmute trick, a
crate whose soundness rests on an unchecked claim — is a human's decision,
asked once with the reason (usually performance or feature completeness), and
never taken on a source's say-so.

**What the RustBelt lineage adds** (peer-reviewed; read in full, safe side
only):

- **Our 0% is our crate's, not the program's.** Safe code is sound only if
  every `unsafe` beneath it — std, each dependency, the compiler — meets its
  obligations (RustBelt, POPL 2018; Jung et al., CACM 2021); unsound _safe_
  APIs reach `forbid(unsafe_code)` crates (Xu et al., TOSEM 2021: 186
  memory-safety bugs, all but one needing `unsafe` somewhere; Rudra, SOSP
  2021: 264 bugs, 76 CVEs, std among them). Choosing a dependency is the
  memory-safety decision here: its `unsafe` surface and review are criteria
  beside point 4's.
- **Owned values and `&mut` keep reasoning local; shared mutation behind
  `&self` defeats it.** Safe code without interior mutability is functional
  in essence (Aeneas, ICFP 2022); signatures alone predict information flow
  in 94% of cases (Flowistry, PLDI 2022); verifiers lean on the same
  (Prusti, Verus). Qin et al. (PLDI 2020): every blocking bug (59) was in
  safe code, 55 from lock misuse, chiefly guards held longer than meant; 13
  non-blocking bugs from interior mutability (check-then-act behind `&self`).
  So: `Cell`, `RefCell`, `Mutex` and atomics only where sharing is the
  subject; a guard's scope is a block that ends before the next await or
  call out; a check and its act are one operation.
- **Typestate fixes the order, not completion.** Rust's types are affine —
  a value can be dropped mid-sequence (Ferrite, ECOOP 2022). Where finishing
  matters, the state is `#[must_use]` and its drop is a defined outcome (an
  abort recorded, a rollback), never a silent one.
- **A witness is a `Result`, never a panic.** `RefCell`'s run-time check
  reports misuse only by panicking (Qin, Insight 9), and a panic breaks a
  protocol's guarantees (Ferrite).
- **Invariants in types make proof cheap** (Prusti: most failed overflow
  proofs hid an assumption about an argument's range — a parsed newtype at
  the boundary states it; Flux, PLDI 2023: refinements cut annotations to
  zero) — the empirical case for items 1 and 4 above.
- Excluded: writing a GhostCell-, Arc- or branded-index primitive ourselves,
  and every rule for writing `unsafe` (Stacked/Tree Borrows, RefinedRust,
  Rudra's patterns) — they apply only inside `unsafe`.

**Limits, in the sources' own words.** These are "ideals to strive for, not
strict requirements" (King); "avoid complex type-hackery" (Minsky); "some
properties are difficult or impossible to express using types" (C-VALIDATE).
Stop where the type needs type-level computation to say what comes next
(Crichton) or where a refactor costs more than the invariant it removes — and
then document the invariant at the check (King).

**Gate.** A ratchet counts, in `crates/*/src`: comparisons with string
literals outside a parser module, `String`-typed state fields, `match` on
`as_str()`, validators returning `bool` or `Result<()>`, and hidden panics;
each count only goes down. A typestate's gate is shown red by a `trybuild`
case where the skipped step fails to compile (this repository's rule that a
gate is shown red, applied to a type).

## Testing: the trophy, on Rust's layers

Breadcrumbs (known): Dodds's trophy; Rust Book 11.3; Meszaros's double names;
Fowler's sociable/solitary, narrow integration, self-initializing fake,
contract tests, non-determinism; Hynek's "don't mock what you don't own";
Rainsberger's "integrated tests are a scam"; Google SWE ch. 11–14 (size vs
scope, fidelity, fakes over mocks); King's parse-don't-validate; typestate;
sans-IO; arrange-act-assert; differential testing against a naive model.

What the sources said that this repository rests on, and is easy to lose:

- **Agents over-mock** (Hora et al., MSR 2026, 23 citations: agents add mocks
  in 36% of commits against 26% for others; mocked tests validate real
  interactions worse) — this section is the guidance that paper calls for.
- **Keeping a mock compatible with the real class is the hard part** (Spadini
  et al., MSR 2017, 102 citations) — hence a contract case per double.
- **The owner of the real implementation writes the fake, and the fake has its
  own conformance tests** (Google ch. 13); a stub cannot hold state (a save is
  not read back), so a fake beats a stub; interaction checks only for
  STATE-CHANGING calls (publish, push), never queries.
- **Fresh Fixture, or an Immutable Shared Fixture with a fresh one on top**
  (Meszaros) — never a mutable shared fixture: it yields Interacting and
  Unrepeatable Tests; statics, singletons and registries are named causes.
  Here: the recorded base read-only beneath a per-case `OverlayFS` layer.
- **Bookkeeping lives on the instance** (Gjengset ch. 6: a writer counting its
  own write-throughs in a field); `cfg(test)` items are invisible to
  integration tests, so shared test utilities sit behind ONE `test-util`
  feature (Gjengset; MS M-TEST-UTIL) — `batten-fsio`'s `memory` feature is
  misnamed, owed (AU34). Every feature combination built and tested (Effective
  Rust 30/32, `cargo-hack`) — owed (AU35).
- **`cargo test` runs a crate's tests on threads by default** (Programming
  Rust ch. 8) — a case passing only serialised has shared state; serialising
  is never the fix.
- **Concurrency defects hide on one thread** and surface where tasks really
  interleave (Async Rust ch. 11); interleavings a live system cannot produce
  are tested by polling futures by hand (`futures-test`, candidate).
- **Never point cases at one shared local server** (Async Rust ch. 11): cases
  race on its state — each case owns its answerer (AU27).
- **I/O failure is driven at the seam**, not by OS tricks (users.rust-lang.org
  140017: EISDIR via a directory as stdin, EBADF, EPIPE, `LD_PRELOAD`, FUSE —
  brittle, and permission bits never bite a root CI runner).
- **One integration binary** (matklad: about 3x compile and 5x artefact size
  otherwise); one test per data case, never a loop hiding which case failed
  (epage).

The layers, here:

- **Static base:** a rule a type or lint can hold is never a test (see
  "Compile time first" for the order). Adopted
  from the API Guidelines (read): C-NEWTYPE, C-CUSTOM-TYPE, C-BUILDER,
  C-VALIDATE, C-DTOR-FAIL, C-SEALED (a seam's implementers are its real one and
  its double), C-STRUCT-PRIVATE, C-NEWTYPE-HIDE; parse-don't-validate and
  typestate within the limits above. In force: `unsafe_code = "forbid"`, clippy
  pedantic under `-D warnings`, `disallowed-methods`/`-types`, `cargo-deny`,
  `cargo-semver-checks`, `#[expect]` over `#[allow]`. Owed (AU32): `trybuild`,
  `wildcard_enum_match_arm`, `const` assertions, the audit of validators
  returning `()`.
- **Unit:** `#[cfg(test)]` beside the code for private decisions without their
  I/O (`markers::scannable`); invariants as `proptest` properties.
- **Integration, the largest:** `tests/it/`, the PUBLIC interface in process.
  Our own code runs for real together — a double between two of our own types
  tests the double. Every external boundary (filesystem, processes and their
  bytes, clock, environment, network and forge, suite tools, MCP) is its
  contract-verified double, ALWAYS: a middle case reaching a real boundary is a
  defect, whatever it would prove.
- **End-to-end, thin:** the binary only where the process boundary is the
  subject (`// PROCESS-BOUNDARY: <reason>`, counted by `binary_spawn_ratchet`,
  baseline 0); the real external system only in a recorder.
- **Test values are typed:** a recording is parsed by production's own parser
  (`schema::listing`, the forge decoder, the config loader) into the
  interface's type; a case varies it in the type system (struct update,
  builder, `proptest` strategy) — never a hand-edited copy of bytes.
- **Which double:** a fake for behaviour, a stub for a canned answer, a spy for
  a state-changing call, a mock only where the interaction is the behaviour.
- **Each case owns a fresh fixture** from a factory, and its counts live on the
  values it owns (`ParseCache`, `Bundle::descriptions`, `Bundle::engines`).
- **A slow or red case is fixed by its fixture:** name its subject, route
  everything else through the seams, keep a process only where it is the
  subject. Never cache a real run, write a shell fixture script, match argv
  strings or raise a timeout. 10 ms is the TARGET nextest flags
  (`.config/nextest.toml`); the ceilings are 10 s per case and 100 ms p95 per
  hook path.

**Each external boundary is one thin vertical slice**, finished — cases moved —
before the next starts:

1. **Seam** — a trait whose one real implementation the RUN carries
   (`Entry::with_suite`, `with_forge`, `with_files`, `with_parse_cache`);
   never a process slot or `thread_local!` (a compio task resumes on another
   thread).
2. **Recorded base** — an `#[ignore]` recorder captures the real system once
   under `tests/fixtures/<boundary>/`, stripping credentials and addresses;
   re-recorded when the dependency moves, its diff naming what moved.
3. **Factory** — the recording parsed to its type, plus typed overrides for
   the shapes e2e never reaches (the error, the empty listing, the huge file,
   the refusal, the clock past a deadline).
4. **Double** — what the dependency or its ecosystem ships; written here only
   with the reason at the code. The slice's task note records that search
   BEFORE any code. Hand-rolling what the ecosystem ships is the failure this
   step exists to stop; shared, real-disk fixtures follow from it.
5. **Contract** — real and double over the recorded base, compared; shown red
   with a planted defect; listed in `binary_spawn_ratchet.rs` `FAKES`, with
   `RECORDINGS`, and `UNRECORDED` only shrinking.
6. **Gates, one per way it can regress** — the type system (only the real
   implementation and the double implement the seam), clippy bans of the direct
   form, the hook's rego refusal of the edit, a standing `[[codemod]]` recipe,
   the ratchets, cargo-mutants on seam and double, both runners, the case-shape
   gates (`wall_clock`, `silent_skip`, `cfg-gated-test`, `ambient_authority`),
   hk and `verify`.

The seam table:

| Boundary                 | Seam on the run                                                     | Recorded base                             | Double                                                              | Real only where                               | Never                                                        |
| ------------------------ | ------------------------------------------------------------------- | ----------------------------------------- | ------------------------------------------------------------------- | --------------------------------------------- | ------------------------------------------------------------ |
| filesystem               | `fsio::files::Files` (`Entry::with_files`)                          | owed                                      | `vfs` `MemoryFS`; `Memory::seeded` = `OverlayFS` over the recording | git through gix, durability, spawned children | `std::fs` or `temp_dir()` in a case; a hand-rolled tree copy |
| engine                   | the library in process (`common::run_in`)                           | —                                         | —                                                                   | the process boundary is the subject           | `common::batten()` for a lap the case does not kill          |
| host environment         | `host::with_env`, `lap_env` — owed onto the run                     | per harness, owed                         | a stated `HostEnv`                                                  | —                                             | `std::env::set_var`; a process-wide slot                     |
| git                      | gix in process                                                      | `gix-testtools` scripts, built once       | `git_cli`, `smart_http`                                             | the git CLI is the subject                    | `git add` + `git commit` per case                            |
| HTTP, forge              | `rest::Fixture` + `fetch::Answering`                                | httpmock recordings per harness and route | httpmock playback                                                   | the recorder                                  | a hand-typed body; a hand-built TLS server                   |
| byte streams             | `exec` child output                                                 | owed                                      | compio's `&[u8]`, `Cursor<Vec<u8>>`, `null`, `repeat`               | the pipe is the subject                       | a pipe or file standing in for bytes                         |
| suite tools              | `Suite` / `LapSuite`                                                | `tests/fixtures/suite/units-list.json`    | the recording, through production's parser                          | the contract                                  | a fixture crate built per case; an argv-matched answer       |
| clock                    | `clock` slot — owed onto the run (`batten-ambient/src/clock.rs:95`) | —                                         | `clock_fake`, or an event the case controls                         | —                                             | `sleep N`; a process-wide clock slot                         |
| config and policy counts | `ParseCache`, `Bundle` (AU26)                                       | the committed config                      | the value's own counts                                              | —                                             | a process counter read as a delta                            |
| MCP servers              | `mcp::dispatch`                                                     | owed                                      | stand-ins, owed a contract                                          | —                                             | hand-typed JSON-RPC                                          |

**The engine side holds the seam, so the case can use it:** a host read goes
through `host::var` (clippy bans `std::env::var`/`var_os`; a direct read
skips the case's stated scope), and a child's environment takes the stated
scope (`exec::spawn_child`, `capture::on_runtime`). A sealed scope removes each
host variable BY NAME: after `env_clear()`, std's `env_remove` deletes from the
builder's map instead of recording a removal, so `get_envs` loses the scrub and
a re-applied override puts the variable back.

**Worked examples, ours** (illustrations of the rules above, in this
repository's idiom; none copied from a source):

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
#[test]
fn the_memory_store_answers_what_the_disk_store_answers() {
    fn script(s: &dyn Store) -> Vec<String> {
        vec![format!("{:?}", s.get("absent")), format!("{:?}", s.put("k", b"v")),
             format!("{:?}", s.get("k")), format!("{:?}", s.put("k", b"w")),
             format!("{:?}", s.get("k"))]
    }
    assert_eq!(script(&OnDisk::under(&scratch::fresh())), script(&InMemory::default()));
}   // planted defect: InMemory::put keeps the first value -> red

// 2. A count on the value the case owns, never `static PARSES: AtomicU32`.
pub struct Loader<'a> { files: &'a dyn Files, parses: Cell<u32> }

// 3. A fresh fixture over the recorded base, varied as a typed value.
let repo = RepoState { default_protected: true, ..recorded_repo() }; // parsed, never hand-typed
let files = Memory::seeded(&repo);    // read-only base below, writable layer above

// 4. A spy only on a state-changing call; queries go to a fake.
struct Publishes(Mutex<Vec<(Ref, Sha)>>); // records publish(), answers Ok

// 5. A property against a naive model: the same generated `Op`s to the real
//    cache and a BTreeMap; any divergence fails, shrunk to the shortest run.

// 6. A static gate proven by a compile failure (trybuild, expected stderr
//    committed): `impl batten_fsio::Files for Mine {}` -> E0277, `Mine: Sealed`.
```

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
