---
batten:
  governs:
    types: [rust, toml]
    paths: ["**/Cargo.toml", "Cargo.lock", "deny*.toml"]
---

# Rust dependencies: what is read, what is chosen, one IO stack

Method: `rules/sources.md`. Implementation sources, in order: the Rust
Project's books and the API Guidelines; Microsoft Pragmatic Rust Guidelines
(`agents/all.txt`), Comprehensive Rust, Effective Rust; Rust for Rustaceans,
Programming Rust; Gjengset, matklad, Tolnay, Palmieri, Biffle.

**A crate is judged on:** a release in the last 12 months; 90-day downloads
RELATIVE to its alternatives (crates.io API, one request a second, generic
User-Agent); licence (`deny.toml`); `cargo tree -e normal` (no tokio runtime
shipped; a test-only dependency stated as one); compio fit (async without a
runtime); its `unsafe` surface and review (our `forbid(unsafe_code)` is our
crate's, not the program's — `rust/types.md`). A candidate failing one is
recorded with the criterion. Companions are read first (gix → `gix-testtools`,
rustls → `rcgen`, serde → `serde_test`).

**Read at the pinned versions:** `compio` 0.19.2 ships `#[compio::test]` behind
`macros` — not enabled, owed. `redb` 5.0.0 `InMemoryBackend` — the in-memory
unit store. `vfs` 0.13.0 `MemoryFS`/`OverlayFS` — used; its `test_vfs!` is not
re-run (vfs runs it on itself, and it checks `vfs::FileSystem`, not our
`files::Files`). `hyper` 1.13.0 ships nothing public for tests — hence httpmock.
`gix-testtools`, `rcgen` — used. `serde_test` 1.0.177, `snapbox`/`trycmd` 1.2,
`futures-test` — candidates for the slice that needs them. Not yet read:
`regorus`, `toml`/`toml_edit`, `jsonschema`, `schemars`, `json5`, `yaml-rust2`,
`struson`, `ignore`/`globset`, `tar`/`zip`, `sysinfo`, `nix`, `rustix`,
`signal-hook`, `etcetera`, `ra_ap_syntax`, `syn`, `object`, the other `compio-*`.

**Decisions by pattern** (version, 90-day downloads). A crate named in a rule
document and not here is a candidate.

- **Double over a seam:** first the seam's own in-memory implementation,
  recording what it was asked, proven by contract. Only where none is feasible
  or the interaction IS the behaviour: `mockall` 0.15.0 (39.5M; no runtime;
  native `async fn` in traits). A spy is an expectation whose
  `returning`/`withf` closure records its arguments. Rejected: `autospy` (838,
  adoption), `unimock` (optional tokio), `faux` ("liberal use of unsafe"),
  `mry` (unfinished), `mocktopus` (nightly), `double`, `mockers` (unmaintained).
- **Async case:** `#[compio::test]` (`compio-macros` 0.2.2) — owed. Never a
  tokio or async-std attribute.
- **Fixtures, parameterised cases:** `rstest` 0.29.1 (48.3M; runtime-agnostic;
  `#[once]` is never dropped — no per-case state in it) — candidate until its
  slice. Rejected: `test-case` (no fixtures), `test-strategy`.
- **Snapshot:** `insta` 1.49.0, only where rendered output IS the
  specification, or for a recording; `INSTA_UPDATE=no` in the lap. Never
  pinning whatever the code emits. Rejected: `expect-test`, `snapbox`.
- **Property, state machine:** `proptest` 1.12.0, regressions committed;
  `proptest-state-machine` a candidate for the step graph and the store.
  Rejected: `quickcheck`, `bolero`.
- **Fuzzing:** `libfuzzer-sys` + `arbitrary` (`fuzz/`). Rejected: `afl`.
- **Compile-fail gate:** `trybuild` 1.0.128, test-only in `batten-core`. Rejected:
  `compile_fail` doctests (pass on any error), `ui_test`.
- **HTTP record and replay:** `httpmock` 0.9.0, admitted test-only with its
  tokio; not revisited without new evidence. `wiremock`, `mockito` are tokio
  too; no compio-native recorder exists.
- **Filesystem:** `vfs` `MemoryFS`/`OverlayFS` for the seam; `tempfile` where
  real disk is the subject. Never a hand-rolled tree copy.
- **Process boundary:** `assert_cmd` + `predicates`, judged in that slice.
- **Environment, clock:** a value on the run. Rejected: `temp-env` (mutates the
  process environment), `serial_test` (isolation by locking), `fake-clock`
  (2020); `mock_instant` judged in the clock slice.
- **Concurrency model checking:** only where a primitive of our own is the
  subject; `loom` models `std` threads, not compio tasks.
- **Adequacy:** cargo-mutants; coverage is a pointer, never a target.

**One IO stack, compio.** The network is hyper's `client::conn` over
`cyper-core`'s adapter with rustls through `compio::tls`. No second runtime
ships: the tokio CRATE does, as library code (hyper's `sync` channels, h2's
`io-util` traits), and every tokio feature that is a runtime or reaches the OS
is refused over the resolved shipped graph (`deny-shipped.toml`, step
`deny-shipped`). The protocol is negotiated per environment, never fitted to
one: HTTP/2 by ALPN, HTTP/1.1 last; HTTP/3 on compio's QUIC where a direct path
allows (QUIC cannot cross an HTTP CONNECT proxy). `cyper`'s own client is out:
its `rustls` feature forces `rustls-platform-verifier`, which brings
`security-framework` on macOS. A fake is proven against the real system's own
recorded answer; batten's live client records through the agent proxy,
authenticated, and httpmock replays to the unchanged client. Recordings live
per harness and route: `tests/fixtures/forge/<harness>/<route>/<status>.yaml`.
