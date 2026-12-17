# Stream IO: input is a stream on one async stack

Read when: adding a read, a wait, a thread, a child process or a network call.

## Requirement

Input is consumed as a stream and never read whole: a file, a pipe and a response
body alike. A fact's inputs reach it as streams on the async runtime. A wait is
an async task, never a thread.

## Choice

compio as the one IO stack. One pump moves every byte between a child and the
engine (`crates/batten-stream`). The runtime lives in `crates/batten-fsio`
(`stream`). HTTP is hyper running on compio through `cyper-core`.

## Stands on

`compio`, `cyper-core`, `hyper`, `struson`

## Not demanded

- No threads at all. Pure computation spread over cores stays on threads.
- That `tokio` be absent from `Cargo.lock`. It resolves there through `hyper`
  and `h2`. What is refused is declaring it: a second IO stack.

## Why

- `rules/rust.md` ("Governing principles") records the ruling, dated 2026-12-12:
  lazy evaluation everywhere, async stream processing on one stack.
- Before the ruling the recorded verdict was "threads stay, because nothing
  measured asks otherwise", and an earlier one split runtimes by IO class. Both
  are superseded there.
- State at `ba6c13604` (2026-12-17; `git grep -c` of each ratchet row's pattern
  over `crates/*/src/**/*.rs`, test modules included): 633 lines with a
  whole-file read, 2 thread spawns, 15 thread-scoped values.
- `rules/rust.md` says three different things about `tokio` in one file: absent
  from the lock, a declared dependency, and refused. That drift is what this
  record is for.

## Built and not built

- Built: the one pump; a child's pipes driven as tasks; HTTP on compio.
- Not built: the whole-file reads above; the stream's file source is still a
  blocking file read (`crates/batten-fsio/src/stream.rs`).

## Revisit when

A path converted to a stream costs more instructions than the eager form it
replaced, shown by `perf-gate`.

## Check

Five ratchet rows that may only fall:

- gate: source read ahead
- gate: path read ahead
- gate: fact read loose
- gate: spawn add ahead
- gate: input bind ahead

The `ambient_authority` test keeps a second IO stack out of the manifests.
