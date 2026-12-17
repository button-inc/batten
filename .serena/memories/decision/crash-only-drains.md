# Crash-only drains: bounded local, bounded off-box, completion is the flush

Read when: writing evidence from a running tool, or changing when a write
becomes durable or leaves the machine.

## Requirement

The engine is crash-only, and that demands tiered asynchrony:

- the local drain window is bounded;
- the off-box drain window is bounded;
- completing a stage waits only for flushing the drain.

Nothing of Batten's sits between a tool and its output.

## Choice

Decided, not built. The tool's result stream is spooled to a file. A local drain
commits finished units in batches with the stream offset. An off-box drain
exports from the store's own not-yet-exported mark. Completion flushes both.

## Stands on

## Not demanded

The bounds' values. The experiment below used 64 units or 50 ms locally and 256
units or 500 ms off the box; those are its settings, not decisions.

## Why

- At `ba6c13604` every store write is its own durable commit, the per-case write
  and the off-box put are synchronous, and no bound is declared.
- An experiment outside the engine, on the engine's store (2026-12-17, 600 test
  cases, 30 interleaved rounds, a shared machine; evidence on CLOUD-3152):
  - the tool alone, 619 ms; through a recorder that tails the spooled stream,
    667 ms; the paired difference, +26 ms, is inside the noise;
  - one wrapper process per case, the head's shape for some cases, 1,368 ms;
  - killed after 100, 300 and 500 units: at most 43 finished units uncommitted,
    recovery about 100 ms, no unit run again;
  - an off-box push delayed by 120 ms held completion for 199 ms and did not
    delay local commits.
- A 5 ms tool doubled to 10 ms through the recorder. "Never slower than raw" does
  not hold for a tool that short.

## Built and not built

- Built: crash-safe single-file writes (`crates/batten-fsio`, `durable`).
- Not built: the spool, both drains and their bounds, completion as only the
  flush.

## Revisit when

A kill test loses more finished units than the declared local bound.

## Check

- gate: path write unsafe

That holds how one file is written. Owed: a kill test that asserts the local
bound as a count of units; an assertion that completion runs only the flush; a
step-path gate on Batten's own instruction count against the raw tool.
