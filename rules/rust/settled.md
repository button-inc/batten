---
batten:
  governs: {}
---

# Rust: settled against a source

Read on demand, before reopening one of these. Both sides are kept so the next
reader does not reopen them without new evidence.

- **The trophy stands.** The pyramid sources (Google's ~80/15/5, Vocke, Cohn)
  are language-neutral and count by unit size; none brings Rust evidence. The
  Rust sources keep our code running together through the public API: matklad
  (one `tests/it/` binary; rust-analyzer's goto-definition test mocks nothing
  and runs in 4 ms), Palmieri (one integration binary), the Rust Book
  (`tests/` = the public API), Gjengset (doubles only at the boundary).
  Google's "unit" is sociable and single-process — small in SIZE — which is
  what our in-process integration cases are. Overturning it needs Rust evidence.
- **Flaky-test quarantine (Fowler):** never — a flake is a defect, fixed by its
  fixture; `suite retry refused` forbids retries.
- **Contract tests off the pipeline (Fowler):** ours replay committed
  recordings every lap; the live comparison is the recorder, run on purpose,
  whose diff is the periodic check.
- **Randomised tests are not regression tests (Fowler):** `proptest` replays
  committed failing seeds, and a property's find becomes a named case too.
- **Wall-clock deadlock bounds (Async Rust ch. 11):** time is an event the case
  controls; a deadlock is a future polled by hand and still pending.
- **Mock time via thread-local runtime state:** banned; time is a stated value
  at the seam.
- **Process per test as the isolation (nextest):** a process per test HIDES
  shared state, and batten runs verbs in process, two runs at once. A case
  passes under nextest and under `cargo test` threads.
- **Doc tests (Effective Rust, five skills):** refused here (CLOUD-813) —
  nextest does not run them, so an unrun doctest reads as coverage.
- **Coverage gates:** not adopted; cargo-mutants is the measure (Just 2014:
  mutant detection correlates with real-fault detection independently of
  coverage; Petrović 2021, Google: developers shown mutants write better tests).
- **Slow tests opted out by a variable (matklad):** never; removed by fakes and
  flagged by nextest at the 10 ms target.
- **`#[cfg(test)]` banned from `src/` (one skill):** the higher tiers keep it.
- **Hand-written state machines everywhere (sans-IO):** adopted for logic over
  byte streams only; async already writes the sequential ones.
- **Parse, don't validate / typestate:** adopted as the default where the
  compiler can hold the rule (`rust/types.md`); Biffle's warning about states
  multiplying is answered with an enum of states carrying typed data, never
  strings.
- **Microsoft's guidelines:** unreviewed by practitioners (HN 3 points, no
  forum thread) — a claim of theirs enters only with a second source. Effective
  Rust's panic-vs-`Result` advice is disputed on HN — not adopted alone. Agent
  skills generally: tier 5.
