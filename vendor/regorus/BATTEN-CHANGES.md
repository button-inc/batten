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
- `Cargo.toml`: an empty `[workspace]` table, so the crate is its own workspace
  root inside batten's tree and its suite runs from its own manifest.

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
2. **`RuleInfo` is borrowed, not cloned, on each rule call.** Both rule-call
   paths in `src/rvm/vm/rules.rs` took `rule_infos.get(..).clone()`, a deep copy
   of the rule's definitions and metadata, before even checking the rule cache.
   They now hold an `Arc` clone of the program and borrow the `RuleInfo` from it;
   the definitions list is borrowed too. It is a pure copy elision with no
   behaviour to turn red, so its proof is upstream's own suite (408 green) and
   the count. Callgrind: 1,094.4M → 919.1M instructions (−16.0%).
3. **A `VmError` is built only when a lookup fails.** The cost was not undefined
   lookups failing: every `.ok_or(VmError::..)` in `src/rvm/vm` built its error,
   `String` fields included, on every successful lookup and then dropped it
   (78M instructions, 8.5%, in `drop_glue::<VmError>`). All 42 are now
   `ok_or_else(|| VmError::..)`. Case:
   `rvm::vm::rules::batten_tests::no_vm_error_is_built_ahead_of_a_failed_lookup`,
   a scan of `src/rvm/vm` that fails over the eager form. Callgrind: 919.1M →
   832.2M instructions (−9.5%).

All three: 1,393.7M → 832.2M instructions (−40.3%).

## Compiler changes

4. **Entry points share one result register.** `compile_from_policy_with_host_await`
   (`src/languages/rego/compiler/rules.rs`) allocated a fresh result register
   for every entry point in the top-level window and never reused it, though
   each entry is only a call and a return. A program with more than 255 entry
   points failed with `RegisterOverflow`, with no span to say why; batten's
   suite program reaches that once a bundle holds that many cases. The first
   entry allocates the register and every later one reuses it. Case:
   `languages::rego::compiler::rules::batten_tests::more_entry_points_than_registers_each_answer_their_own_rule`
   (300 entry points, each answering its own rule).
