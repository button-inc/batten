---
batten:
  governs:
    types: [rust]
---

# Rust: compile time first — make the wrong program fail to build

**The principle (language-agnostic).** Make illegal states unrepresentable
(Minsky: one variant per state, each carrying its own data). Parse, don't
validate (King): check input once, at the boundary, into a type that carries
the proof, pushed up "as far as possible, but no further". A check whose result
can be dropped can be deleted without a type error — a validator returning `()`
is that check.

**Its Rust implementation, in this order** (C-VALIDATE ranks the first two):

1. **The type holds it.** An enum where there are alternatives (C-CUSTOM-TYPE,
   never `bool` or a sentinel — Effective Rust Item 1); a newtype with a
   private field and a `TryFrom` constructor where a primitive has a rule
   (C-NEWTYPE; Effective Rust 5–6; Programming Rust ch. 9, 22). A comment
   saying when a field is valid is the sign the type is missing.
2. **The order is a type (typestate)** where our code fixes the order: the
   step is a type parameter and each transition consumes `self` (Biffle,
   Hobden, Teller). States are sealed (C-SEALED); methods that keep the state
   take `&mut self`; state data lives in the state, never an `Option`.
3. **The match is exhaustive** over our own enums, no `_`: a new variant is a
   compile error at every site that must decide it.
4. **Only then a run-time check, and it returns a witness** — for a fact the
   program cannot know until it runs (the store's contents, a remote's answer),
   checked once, returning a value whose construction proves it (King;
   Crichton). Errors from the environment are `Result` (Effective Rust 18);
   panics are for broken internal invariants only, and hidden panics
   (`unwrap`, `expect`, `unreachable!`, indexing) are found by a gate.

**State machines: typestate where our code fixes the order, an enum where the
state is chosen at run time — strings never.** A typestate value cannot be
stored and switched without an enum wrapper (Wuyts: ~50 lines for three
states; Hobden: a parent needs the same). So a lifecycle our code drives step
by step is typestate; a state read back from a store, a receipt or a board, or
decided by an outside answer, is an enum whose variants carry their data, with
transitions as methods returning the next variant or an error.

**External strings are parsed at the edge, once** into an enum (Crichton;
Effective Rust 5 `TryFrom`); never `match` on strings in the logic. An open set
keeps what it could not name in a variant holding the original text — a parser
that discards hides data. Wire formats keep their text through `serde` renames.

**Inside provable correctness only.** `unsafe` is 0% of this codebase and stays
banned (`unsafe_code = "forbid"`). Anything outside provable correctness — an
`unsafe` block, a transmute trick, a crate whose soundness rests on an
unchecked claim — is a human's decision, asked once with the reason (usually
performance or feature completeness), never taken on a source's say-so.

**What the RustBelt lineage adds** (peer-reviewed, safe side only):

- **Our 0% is our crate's, not the program's** (RustBelt, POPL 2018; Xu et al.
  TOSEM 2021; Rudra, SOSP 2021: unsound safe APIs reach `forbid` crates).
  Choosing a dependency is the memory-safety decision here.
- **Owned values and `&mut` keep reasoning local; shared mutation behind
  `&self` defeats it** (Aeneas; Flowistry: signatures predict information flow
  in 94% of cases). Qin et al. (PLDI 2020): all 59 blocking bugs were in safe
  code, 55 from lock misuse, chiefly guards held too long. So `Cell`,
  `RefCell`, `Mutex` and atomics only where sharing is the subject; a guard's
  scope ends before the next await or call out; a check and its act are one
  operation.
- **Typestate fixes the order, not completion** — a value can be dropped
  mid-sequence (Ferrite). Where finishing matters, the state is `#[must_use]`
  and its drop is a defined outcome, never a silent one.
- **A witness is a `Result`, never a panic** (Qin; Ferrite).
- **Invariants in types make proof cheap** (Prusti; Flux).

**Limits, in the sources' words:** "ideals to strive for, not strict
requirements" (King); "avoid complex type-hackery" (Minsky); "some properties
are difficult or impossible to express using types" (C-VALIDATE). Stop where
the type needs type-level computation, or where a refactor costs more than the
invariant it removes — then document the invariant at the check.

**Gate.** `stringly_state_ratchet.rs` counts, in `crates/*/src`, comparisons
with string literals outside a parser module, `String`-typed state fields,
`match` on `as_str()`, validators returning `bool` or `Result<()>`, and hidden
panics, against `bench/suites/STRINGLY`; each count only goes down. A
rule a type holds is kept by a program that must not compile
(`crates/batten-core/tests/compile_fail/`, `trybuild`, the lap's `tree-gates`
step); a new typestate or witness adds its skipped step there.
