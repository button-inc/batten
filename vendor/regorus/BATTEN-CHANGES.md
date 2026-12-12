# Batten's changes to regorus 0.15.0

This is regorus 0.15.0 from crates.io, vendored as a `[patch.crates-io]` path
crate (CLOUD-2904). Only the library is kept: `src/`, `build.rs`, `Cargo.toml`,
`LICENSE` and `README.md`. Each change below is listed so it can go upstream.

## Packaging

- `Cargo.toml`: the `[[example]]`, `[[test]]` and `[[bench]]` target sections
  are removed, because their source directories are not vendored.

## Evaluation-cost changes

Measured with callgrind on batten's
`release_tracking::the_clean_fixture_passes`, warm: 1,374M instructions, 98.94%
of them inside the regorus VM.

1. **The cached `Regex` is handed out shared.** _Pending._
2. **`RuleInfo` is borrowed, not cloned, on each rule call.** _Pending._
3. **No `VmError` is built for an undefined lookup.** _Pending._
