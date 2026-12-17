# Evidence: a receipt is the evidence of one fact, on every gate

Read when: adding a receipt, a store table, a journal, or anything a gate reuses
instead of re-deriving.

## Requirement

A receipt is the evidence of one fact. Every gate uses the same evidence model:
hook calls, commit-time gates, `check`, steps and landing. Landing is one
consumer of it and has no path of its own. A cold step through Batten is never
slower than the same step run raw.

## Choice

One embedded store with one record shape and a table per kind
(`crates/batten-facts`, `unit_store`), and one validity predicate
(`crates/batten/src/receipt.rs`).

## Stands on

`redb`

## Not demanded

redb rather than another embedded store.

## Why

- Landing machinery is on the hook path today. Opening the store arms the
  receipt publisher: a hook call did 4,546 store reads with it armed and 10
  without; 42.5 ms against 33.0 ms (2026-12-17, 40 runs each, `hyperfine`).
- All 152 receipt conformance cases act through a landing lap. None names a hook,
  `check`, a commit-time gate or a claim.
- The test runner's own record of a run cannot be the evidence. Killed mid-run,
  its rerun refused the record three times of three. After the code under test
  was broken, its rerun ran 0 of 600 cases and exited 0 where a plain run failed
  597 (2026-12-17, runner 0.9.152).
- The store refuses intact files as torn when several short-lived processes share
  a small store: 5 of 6 runs with one writer and three readers (2026-12-17).

## Built and not built

- Built: fifteen tables in one store; landing answers from the shared predicate.
- Not built: evidence that still lives outside the store (the dispatch ledger,
  receipt files, per-case marker files); per-unit evidence for any tool but one
  test runner; a step row that can declare its units.

## Revisit when

A gate surface needs evidence the one record shape cannot carry.

## Check

The receipt conformance suite, a test, and for the lap only. Owed: a gate of its
own; conformance cases for the other surfaces; a ratchet on evidence written
outside the store; the suite's own "no excess over raw" case, which it marks
owed.
