---
batten:
  governs:
    types: [rust]
---

<!-- batten: rendered from <preset:rust-quality>/rust.md; it is rewritten by `batten wiring register --all`, never edited here -->

# Rust: the rules every edit follows

Shipped by batten's `rust-quality` preset. Read it whole before a Rust edit;
a repository's own rule documents add to it, never replace it.

1. **Evidence before code.** The principle from language-agnostic engineering
   sources (King, Minsky, Fowler, Beck, Meszaros, Feathers); the Rust
   implementation from Rust's own books and guidelines (the Rust Book, the API
   Guidelines, Effective Rust, Rust for Rustaceans); a dependency read at its
   pinned version for its own API and what it ships for testing. A
   dependency's internals are never evidence for a pattern; download counts
   judge a dependency, never a pattern.
2. **Compile time first.** Make illegal states unrepresentable; parse, don't
   validate. In order: the type holds the rule (an enum for alternatives, a
   newtype with a private field and `TryFrom` for a constrained primitive);
   the order is a type (typestate, each transition consuming `self`) where
   your code fixes the order; matches over your own enums are exhaustive, no
   `_`; only then a run-time check, returning a value whose construction
   proves it passed. External strings are parsed once at the edge into an
   enum; strings are never state. Errors from the environment are `Result`;
   a panic is for a broken internal invariant only.
3. **No `unsafe`** (`unsafe_code = "forbid"`). Anything outside provable
   correctness is a human's decision, asked with its reason. Your crate's
   `forbid` is not the program's: choosing a dependency is the memory-safety
   decision.
4. **Owned values and `&mut` keep reasoning local.** `Cell`, `RefCell`,
   `Mutex` and atomics only where sharing is the subject; a guard's scope ends
   before the next await or call out; a check and its act are one operation.
   No process-wide or thread-local state stands in for passing a value down.
5. **The testing trophy, not the pyramid.** Static checks are the base; the
   largest layer is integration: your own code running for real together, in
   process. Every external boundary (filesystem, processes, clock,
   environment, network) is a double on a seam the run carries, proven
   against the real system by one contract case. Each case owns a fresh typed
   fixture from a factory; nothing is shared between cases. The real binary
   only where the process is the subject. A recording of the real system is
   the base a case's typed values override, never a snapshot of whatever the
   code emits.
6. **A rule ships with its mechanism.** A gate decides by a command and an
   exit code; it is shown failing before it is trusted, and a surviving
   mutant (cargo-mutants) refutes it.
7. **More than three sites of one shape is a codemod**, run to zero and run
   again to rewrite nothing; never a text replace over Rust.
