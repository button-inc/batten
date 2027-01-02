---
batten:
  governs:
    types: [rust, toml]
    paths: ["crates/**/src/**", "clippy.toml"]
---

# Rust concurrency: lazy, streamed, one IO stack

**Lazy evaluation everywhere.** Nothing is computed until something reads it,
and nothing twice in one call. A fact, a projection, a render or a parse is
acquired on first read and shared through the call; a mediated-call fact is
projected only when a loaded module reads it. No per-thread content cache
stands in for passing the one value down.

**100% async stream processing, on compio** (CLOUD-3135). Input is consumed as
a stream, never read whole — a file, a pipe and a response body alike; a body is
never collected to a `Vec` before its consumer reads it. Concurrency is async
tasks, not a thread per pipe. Files, children and the network run on compio
(io_uring on Linux with a polling fallback, IOCP on Windows, a pool on macOS);
the socket, the CONNECT tunnel and the TLS session are tasks of the call's
runtime. The shipped-closure rule is `rust/dependencies.md` "One IO stack".

**An OS thread has two owners and no other home, and clippy bans every
spelling** (`thread::spawn`, `thread::scope`, `Builder::spawn`,
`Builder::spawn_scoped`). `batten_ambient::thread` owns scoped compute
(`fan_out`, `fan_out_arriving`, `both`); `batten_ambient::reactor` owns the one
background thread, one compio runtime that every process-lifetime wait runs on
as a task (`reactor::spawn`, and `off_clock` for work no caller waits on). A
child's exit watch (`exec::lifeline`) and a background pass beside a
synchronous caller (`exec::Coalesced`) are tasks on the reactor, not threads.
A wait within one call — on a child, a pipe, a file, a clock — is a task on
`batten_ambient::runtime::shared()`, bounded by `batten_ambient::clock::within`;
a watcher of a child is a future `capture::drive` polls beside it. Only the two
owners carry an `#[expect]`. A case whose SUBJECT is threads keeps them, with
the `#[expect]` saying so; a case spawning a thread to get something else done
has missed its seam.

**At most one runtime per invocation, current-thread.** Measured: a
current-thread runtime costs +0.14 ms p50, noise against the 100 ms ceiling; a
multi-thread one +1.68 ms and a worker per core, for one call's IO with nothing
to steal. `clippy.toml` bans `Builder::new_multi_thread` and `tokio::signal::*`
(signals stay `signal-hook`'s one registry).

**Concurrency never costs byte-stability.** Facts resolved concurrently are
merged deterministically, so findings stay byte-stable under `-J`; asserted with
a counter and a repeat-run comparison, never wall clock.

**The store lock is an OS advisory lock** (std `File::try_lock`), because the
kernel releases it when its holder dies: a supervisor killed mid-write leaves a
reader a defined prefix, not a lock nobody can release.

**Tree-surface acquisition stays serial below ~900 declared documents** —
measured at ~5.4 µs per document against a ~5 ms process floor; bring a number
over that and it moves.

**The gate is five `batten.toml` ratchet rows** against `origin/main`, judged
at the call and in `enforce-tree`: `source read ahead` (`read_to_string(`,
`read_to_end(`, `.lines().collect`), `path read ahead` (`fs::read(`,
`fsio::read(`), `fact read loose` (`in Fact::ALL`), `spawn add ahead`
(`thread::spawn(`, `thread::scope(`) and `input bind ahead` (`thread_local!`).
A count may only fall. A whole-tree count is a gate, never a test case. A groom
checks each row against these principles (`skills/groom/SKILL.md`, check 8).
