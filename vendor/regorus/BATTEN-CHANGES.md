# Batten's changes to regorus 0.15.0

This is regorus 0.15.0 from crates.io, vendored as a `[patch.crates-io]` path
crate (CLOUD-2904). Only the library is kept: `src/`, `build.rs`, `Cargo.toml`,
`LICENSE`, `README.md` (which `lib.rs` includes), and the `tests/` data that the
library's own unit tests read: `native_depth_support/`, `interpreter/`,
`rvm/vm/suites/` and `scheduler/analyzer/`, so upstream's suites run against
every change below (`cargo test --manifest-path vendor/regorus/Cargo.toml --lib
--features cache`). Each change below is listed so it can go upstream.

## Packaging

- `Cargo.toml`: the `[[example]]`, `[[test]]` and `[[bench]]` target sections
  are removed, because their source directories are not vendored.

## Evaluation-cost changes

Measured with callgrind on batten's
`release_tracking::the_clean_fixture_passes`, warm: 1,393.7M instructions, 98.94%
of them inside the regorus VM.

1. **The cached `Regex` is handed out shared.** `REGEX_CACHE` holds
   `Arc<Regex>` and `get_or_compile_regex` returns the `Arc`. Upstream returned
   `re.clone()`, and a cloned `regex::Regex` gets a fresh match-cache `Pool`, so
   every match rebuilt its search state. `src/builtins/regex.rs`, `src/cache.rs`.
   Case: `builtins::regex::batten_tests::a_cached_pattern_is_handed_out_shared`.
   Callgrind: 1,393.7M → 1,094.4M instructions (−21.5%).
2. **`RuleInfo` is borrowed, not cloned, on each rule call.** _Pending._
3. **No `VmError` is built for an undefined lookup.** _Pending._
