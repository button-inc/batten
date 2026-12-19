# Design invariants an agent keeps dropping

Read before any change to IO, facts, policy evaluation, tests or spawns, and
again after every context compaction: a summary keeps the task and loses these.
Each is stated, then the check that holds it. An invariant with no check is
owed one; say so on the row, never in a comment.

1. **IO is 100% lazy and streaming, on one stack: compio.** No whole-file read
   and no whole-document parse anywhere, the reader module included. JSON is
   struson, YAML is an event parser, TOML a chunk-fed lexer; frontmatter reads to
   its closing fence and never the body. _Check:_ clippy bans the eager forms in
   every crate (CLOUD-3135, task S1).
2. **Facts are a lazy, reified DAG.** A fact resolves only when a bound consumer
   reaches it (no consumer, no read). Facts consume facts; streams are leaves.
   Each fact is a keyed node resolved once; the leaves on one source share one
   fused streaming pass. _Check:_ opens == distinct sources with a bound key
   (`DOCUMENTS_ACQUIRED`; task S5).
3. **The rego boundary is shaped by the RVM bytecode.** The compiled bundle's
   read set (`policy.rs` `tree_reads`/`call_reads`/`fact_reads`) binds the facts;
   a document crosses as the paths the policy can load, never whole; values are
   built into the VM's type once. `Opaque` is a defect, not build-everything.
   _Check:_ keys per evaluation == read-set size (task S6).
4. **One producer, many consumers stays lazy.** Fuse consumers into one pull
   pass; where they cannot fuse, one bounded shared buffer whose window is in
   its type (`compio-rs/see` unsync watches carry offsets). Never an unbounded
   tee or a per-consumer copy.
5. **Ambient authority has one owner: `batten-ambient`, doors only.** Spawns
   (`process`, a closed `Program` enum), env (`host`), threads (`thread`
   `fan_out`/`both`), time (`clock`), the blocking lock (`lock::raced`),
   long-lived waits (`reactor`). No waiver of `disallowed_*` anywhere else.
   _Check:_ `ambient_authority_is_waived_nowhere_but_its_one_owner`;
   `crate-allow-batten-ambient` (reaches no internal crate).
6. **The testing trophy, built from recordings, one boundary slice at a time.**
   The portfolio is the full trophy on Rust's layers (`rules/rust.md` "The test
   portfolio"). It opens with PROUDLY FOUND ELSEWHERE: before writing any
   pattern, double or helper, read what the dependency under test ships at the
   pinned version, then its companion crates, then the ecosystem's established
   crate, judged on evidence (maintenance, adoption, licence, `cargo tree`
   cost, fit); write it here only with the reason at the code. Every decision
   records its evidence (source read, alternatives, reason); recall is a
   hypothesis, never evidence. The static base is the Rust API Guidelines
   items read 19 Dec (C-NEWTYPE, C-CUSTOM-TYPE, C-BUILDER, C-VALIDATE,
   C-DTOR-FAIL, C-SEALED, C-STRUCT-PRIVATE, C-NEWTYPE-HIDE, ...) plus the lints
   in force; what is not yet read is listed as not yet doctrine; unit cases in `#[cfg(test)]` over private decisions,
   `proptest` properties, doc tests; the integration middle, largest, in
   process over the public API, data-driven; a thin e2e top; cargo-mutants and
   fuzzing as adequacy. TEST VALUES ARE TYPED: a recording is parsed by
   production's own parser into the interface's type, and a case varies that
   value in the type system (struct update, builder, `proptest` strategy) —
   never a hand-edited copy of recorded bytes. Doubles by Meszaros's names
   (dummy, stub, spy, mock, fake); our own code always runs for real (never doubled
   against itself); every external boundary (fs, processes, clock, env,
   network, suite tools, MCP) is always its contract-verified double — the real
   system only in the contract case and recorder, never in a unit or
   integration case; within that, a fake for behaviour,
   then stub/spy, a mock only where the interaction is the behaviour. Each case
   owns a fresh fixture; isolation never depends on the runner (nextest
   per-process and `cargo test` threads both pass).
   Tests run in process; the binary is spawned only where the process is the
   subject. Every true boundary is ONE THIN VERTICAL SLICE, finished (cases
   moved) before the next: (1) a seam the run carries as a value, never a
   process-wide slot or `thread_local!`; (2) a recorded base — the real
   system's answer captured once by an `#[ignore]`d recorder, the thin e2e top;
   (3) a factory handing each case a FRESH fixture = the recording parsed to
   its type + the typed overrides its scenario needs (shapes e2e never
   reaches), never typed from scratch, never shared; (4) the double from the ecosystem — first what the
   dependency under test ships for testing, then the idiomatic crate (`vfs`
   OverlayFS/MemoryFS, `gix-testtools`, httpmock, `rstest`,
   `#[compio::test]` — the catalogue in `rules/rust.md`, each with its
   evidence). Corroborated order: the seam's REAL in-memory double first (a
   working implementation that records what it was asked, contract-proven),
   `mockall` only where none is feasible; `autospy` rejected on adoption.
   Test utilities behind one `test-util` feature. Hand-written
   only with the reason at the code; (5) one contract case, real against
   double over the recording, shown red with a planted defect, listed in
   `FAKES`; (6) the whole gate stack, one per way the slice can regress:
   the type system (only the seam's implementers, private constructors),
   clippy bans, the hook's rego refusal, a standing codemod recipe, the
   ratchet cases (`FAKES`/`RECORDINGS`/`UNRECORDED`, spawns, marks, modules),
   cargo-mutants, the suite passing under both nextest and `cargo test`, the
   case-shape gates, hk and `verify`. The table is `rules/rust.md`'s.
   A slow or red case is fixed by its fixture: name its subject, seam
   everything else; never profile, cache or time-bump real setup. 10 ms is a
   TARGET on the 10/100 pattern (nextest flags at 10 ms; hook paths 10 ms
   target, 100 ms p95 ceiling), never "every test under 10 ms".
   _Check:_ `every_fake_is_proven_against_what_it_fakes`.
7. **Codemods, never regex, for Rust rewrites.** Recipes are schema-checked files
   in their preset (any data language, by extension), semver-declared, with
   decoy fixtures, run by the pinned engine. _Check:_ `path edit loose` warns on
   a scripted `.rs` rewrite.
8. **Versions are declared.** Recipe files `requires` against `RECIPE_SCHEMA`;
   rego modules owe the same against the policy ABI (CLOUD-3147).
