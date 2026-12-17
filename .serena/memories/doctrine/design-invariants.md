# Design invariants an agent keeps dropping

Read before any change to IO, facts, policy evaluation, tests or spawns, and
again after every context compaction: a summary keeps the task and loses these.
Each is stated, then the check that holds it. An invariant with no check is
owed one; say so on the row, never in a comment.

1. **IO is 100% lazy and streaming, on one stack: compio.** No whole-file read
   and no whole-document parse anywhere, the reader module included. JSON is
   struson, YAML is an event parser, TOML a chunk-fed lexer; frontmatter reads to
   its closing fence and never the body. _Check:_ clippy bans the eager forms in
   every crate (CLOUD-3135, task S1). _Why:_ `mem:decision/stream-io`.
2. **Facts are a lazy, reified DAG.** A fact resolves only when a bound consumer
   reaches it (no consumer, no read). Facts consume facts; streams are leaves.
   Each fact is a keyed node resolved once; the leaves on one source share one
   fused streaming pass. _Check:_ opens == distinct sources with a bound key
   (`DOCUMENTS_ACQUIRED`; task S5). _Why:_ `mem:decision/fact-graph`.
3. **The rego boundary is shaped by the RVM bytecode.** The compiled bundle's
   read set (`policy.rs` `tree_reads`/`call_reads`/`fact_reads`) binds the facts;
   a document crosses as the paths the policy can load, never whole; values are
   built into the VM's type once. `Opaque` is a defect, not build-everything.
   _Check:_ keys per evaluation == read-set size (task S6). _Why:_
   `mem:decision/policy-evaluation`.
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
6. **The testing trophy, with real fakes.** Tests run in process; the binary is
   spawned only where the process is the subject. Every true boundary is a seam
   with an in-memory fake: git through gix-testtools scripted fixtures and the
   in-memory object store (never the git CLI), HTTP through `fetch::stand_in`,
   the suite tool (cargo, nextest, cargo-mutants) through a typed
   `mutate::schema::Suite` fake installed with `with_suite`, never an
   argv-matched canned answer and never a shell fixture script, env through
   `host::with_env`. A slow or red case is fixed by its fixture: name its
   subject, seam everything else; never profile, cache or time-bump real setup.
   Target 10 ms a test; a conversion that does not move the number is not
   counted.
7. **Codemods, never regex, for Rust rewrites.** Recipes are schema-checked files
   in their preset (any data language, by extension), semver-declared, with
   decoy fixtures, run by the pinned engine. _Check:_ `path edit loose` warns on
   a scripted `.rs` rewrite.
8. **Versions are declared.** Recipe files `requires` against `RECIPE_SCHEMA`;
   rego modules owe the same against the policy ABI (CLOUD-3147).
