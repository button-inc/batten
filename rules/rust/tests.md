---
batten:
  governs:
    types: [rust, toml]
    paths: ["crates/**/tests/**", "fuzz/**", ".config/nextest.toml"]
---

# Rust tests: the trophy, on Rust's layers

Breadcrumbs (known): Dodds's trophy; Rust Book 11.3; Meszaros's double names;
Fowler's sociable/solitary, narrow integration, self-initializing fake,
contract tests; Hynek's "don't mock what you don't own"; Rainsberger;
Google SWE ch. 11–14 (size vs scope, fidelity, fakes over mocks); sans-IO;
arrange-act-assert; differential testing against a naive model. Doubles at a
boundary: `rust/boundaries.md`. Case shape: `rust/cases.md`.

**What the sources said that this rests on:**

- **Agents over-mock** (Hora et al., MSR 2026: mocks in 36% of agent commits
  against 26%; mocked tests validate real interactions worse).
- **Keeping a mock compatible with the real class is the hard part** (Spadini
  et al., MSR 2017) — hence a contract case per double.
- **The owner of the real implementation writes the fake, with its own
  conformance tests** (Google ch. 13); a stub cannot hold state, so a fake beats
  a stub; interaction checks only for STATE-CHANGING calls, never queries.
- **Fresh Fixture, or an Immutable Shared Fixture with a fresh one on top**
  (Meszaros) — never a mutable shared fixture; statics, singletons and
  registries are its named causes. Here: the recorded base read-only beneath a
  per-case `OverlayFS` layer.
- **Bookkeeping lives on the instance** (Gjengset ch. 6); shared test utilities
  sit behind ONE `test-util` feature (Gjengset; MS M-TEST-UTIL), as
  `batten-fsio`'s do. Every feature combination is checked
  (`cargo-hack`, step `feature-powerset`).
- **`cargo test` runs a crate's tests on threads** — a case passing only
  serialised has shared state; serialising is never the fix.
- **Concurrency defects hide on one thread** (Async Rust ch. 11); interleavings
  a live system cannot produce are tested by polling futures by hand.
- **Never point cases at one shared local server** — each case owns its
  answerer (AU27).
- **I/O failure is driven at the seam**, never by OS tricks (EISDIR, EBADF,
  EPIPE, `LD_PRELOAD`, FUSE — brittle, and permission bits never bite root).
- **One integration binary** (matklad: ~3x compile and 5x artefact size
  otherwise); one test per data case, never a loop hiding which case failed.

**The layers, here:**

- **Static base:** a rule a type or lint can hold is never a test
  (`rust/types.md`). In force: `unsafe_code = "forbid"`, clippy pedantic under
  `-D warnings`, `disallowed-methods`/`-types`, `cargo-deny`,
  `cargo-semver-checks`, `#[expect]` over `#[allow]`, `const` assertions for a
  fact about constants (clippy refuses it at run time), `trybuild` for a
  program the types refuse. Owed (AU32): `wildcard_enum_match_arm`.
- **Unit:** `#[cfg(test)]` beside the code for private decisions without their
  I/O; invariants as `proptest` properties.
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
  into the interface's type; a case varies it in the type system (struct
  update, builder, `proptest` strategy) — never a hand-edited copy of bytes.
- **Which double:** a fake for behaviour, a stub for a canned answer, a spy for
  a state-changing call, a mock only where the interaction is the behaviour.
- **Each case owns a fresh fixture** from a factory, and its counts live on the
  values it owns (`ParseCache`, `Bundle::descriptions`, `Bundle::engines`).
- **A slow or red case is fixed by its fixture:** name its subject, route
  everything else through the seams. Never cache a real run, write a shell
  fixture script, match argv strings or raise a timeout. 10 ms is the TARGET
  nextest flags; the ceilings are 10 s per case and 100 ms p95 per hook path.
