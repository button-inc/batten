---
batten:
  governs:
    types: [rust]
---

# Rust conventions

The general Rust rules ship in the `rust-quality` preset
(`.batten/presets/rust-quality/rust.md`, rendered by `batten wiring register
--all`); this repository's parts below add to them.

**Binding on every Rust edit:**

1. Evidence before code (`rules/sources.md`): the principle from
   language-agnostic sources, the Rust implementation from Rust sources, a
   dependency from its pinned source — never recall, never a dependency's
   internals as a pattern.
2. Compile time first (`rust/types.md`): the type holds the rule, then
   typestate, then exhaustive matches, then a run-time check returning a
   witness. Strings never as state. `unsafe` is banned; anything outside
   provable correctness is a human's decision.
3. The trophy (`rust/tests.md`): our code runs for real together in process;
   every external boundary is a contract-verified double on the run; each case
   owns a fresh typed fixture; no process-wide or thread-local state.
4. One IO stack, compio, lazy and streamed (`rust/concurrency.md`); no second
   runtime ships (`rust/dependencies.md`).
5. More than 3 sites of one shape is a codemod recipe (`skills/codemod/`).

**The parts, by what each governs** (each arrives whole — under the spill
threshold — and is read before an edit it governs):

| Part                   | Governs                                         |
| ---------------------- | ----------------------------------------------- |
| `rules/sources.md`     | every file: how a decision is sourced           |
| `rust/types.md`        | all Rust: types, typestate, witnesses, `unsafe` |
| `rust/dependencies.md` | Rust and manifests: crates chosen, IO stack     |
| `rust/concurrency.md`  | Rust sources: laziness, streams, threads, locks |
| `rust/spawns.md`       | Rust sources: process spawns                    |
| `rust/tests.md`        | Rust tests: the trophy's layers                 |
| `rust/boundaries.md`   | Rust tests and seams: one slice per boundary    |
| `rust/cases.md`        | Rust tests: the shape of every case             |
| `rust/settled.md`      | nothing; read before reopening a decision       |

The per-module map — every `src/*.rs` file and what it owns — is
`mem:engineering/module-map`.
