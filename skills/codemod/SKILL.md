---
name: codemod
description: Migrating many call sites at once with a lossless Rust codemod instead of one edit per site — when a mechanical rewrite spans more than a handful of files, how to drive `crate::codemod` in one pass, what it can and cannot see, and the gate that keeps the migrated form from regrowing. Use whenever a mechanical change has more than 3 sites, counted before the first edit — then it starts as a recipe, never as hand edits or a regex.
---

# Codemods: one pass, counted, then gated

A migration of N sites by hand is N tool calls, N chances to miss one, and no
proof the count reached zero. A codemod is one program, one run, and a number.
The substrate is `crates/batten-base/src/codemod.rs` (CLOUD-1580): `ra_ap_syntax`'s
lossless tree, so every byte outside an edit prints back identical, and a file
the parser rejects is **could-not-look**, never silently skipped.

## When to reach for it — a hard limit, decided first

- **Count the sites before the first edit. More than 3 is a recipe from the
  start.** These changes run to dozens and often hundreds of sites (709 binary
  spawns, 145 `lock_wait` paths, 27 `std::fs` reads on #1276); a recipe does all
  of them safely in one run and prints its count.
- Never the sequence hand edits, then a regex when they stall, then a recipe
  last: every step before the recipe is spent and redone, and a regex's wrong
  edits snowball (`path edit loose`).
- No primitive fits? Add it first (step 2), then run the recipe. Scripting
  around a missing primitive is the regex route by another name.
- The shape must be syntactic: a method name, a call path, a chain, an
  attribute. A change that needs a judgement per site is not a codemod.

## The loop

1. **Test first, on a fixture built to break a splicer.** A primitive's test goes
   in `crates/batten/tests/it/codemod.rs`; a recipe's as
   `fixtures` in its own TOML under `crates/batten-codemods/recipes/`, which
   `batten codemod run` checks before it writes. Put the target spelling inside a string,
   a comment, a `use`, a longer path (`x::fs::read`), a method of the same name
   and a macro argument — before the real call. Assert the real call changes
   and every decoy is kept byte-for-byte. A text replace must fail this test.
2. **Add the primitive to `codemod.rs` if none fits.** Existing ones:
   `rename_method_calls` (method name), `redirect_calls` (call callee path,
   including inside macro token trees), `rewrite_paths` (a path wherever it is
   spelled), `rewrite_calls_by_chain` (a call by the chain it ends),
   `ensure_use` and `import_for_calls` (an import, once per scope, a name
   already inside a group counted), and `lint_escapes`/`lint_attributes`
   (counting). Pure: text in, text out.
   2a. **A recipe that SWAPS ONE THING FOR ANOTHER proves the replacement equivalent
   FIRST**, with a case that runs one real site both ways and compares
   everything the site reads (exit code, both streams, the environment it
   carries, its working directory). A recipe's fixtures prove the text, never
   the behaviour. Measured on #1276 (16 Dec): `binary-spawns-in-process` and
   `engine-calls-in-process` swapped `batten()` for an in-process builder that
   differed five ways (starting environment, default directory, run-wrapper,
   `--help` mapping, hidden verbs), found one red at a time across ~120 cases.
   2b. **Close the leaks the swap depends on BEFORE applying it.** An in-process
   swap is only as good as the seam: search for every read that bypasses it
   (`std::env::var`/`vars_os`, gix's own environment, clap `.env`, `etcetera`,
   a child built from the process environment) and fix those first. Each one
   left surfaced as a red after 148 sites had already moved. A process-lifetime
   cache keyed by nothing (a `OnceLock` read of `.`) is the same leak: a
   second in-process call in another repository reads the first one's answer
   (`mutate::declared_mutate`, 16 Dec). Key it by what it read.
   2c. **Declare the exclusions in the primitive, not after.** A site whose subject
   the swap removes (a `// PROCESS-BOUNDARY` spawn, a held socket, a kill) is
   skipped by the primitive from its first run. A skip list added after a
   wrong rewrite is one that already rewrote.
3. **Write the migration as a RECIPE FILE**, never a throwaway driver: a
   document in the schema `schema/codemod.schema.json` (`requires`, `edition`,
   `skip`, `steps` of primitives, `fixtures`, and `bases` when a path's spelling
   depends on the file, `tree` for a whole-tree restructuring). A consumer's
   migration ships in the preset that owns it (`Manifest::codemods`); this
   repository's own are `[[codemod]]` rows in `batten.toml` naming files under
   `crates/batten-codemods/recipes/`. Every migration is kept: the tree it
   already migrated is its regression test, and `doctor` flags it `pending` if
   the migration regresses.
4. **Pilot, then fan out.** Apply to ONE file first (`roots` naming it), run
   that file's cases, fix what they show, and only then widen `roots`. A
   61-file first application mixes every cause into one red run, and on a
   repository that pins its own source (`batten engine pin source`) the pin is
   stale after every write: recipe, `fix`, `hk fix`, then build and pin, then
   test, in that order, or the run measures the pin.
   **Then run it**: `batten codemod list` dry-runs every available recipe
   (`<name> pending <files>` or `current`); `batten codemod run <name>` applies
   one and prints `rewrote N of P parsed, S scanned`. It is lazy: each file is
   streamed for the recipe's literal identifiers and only a candidate is parsed.
   Then count what is left with `Grep`. The remainder is the codemod's blind
   spot: read each one. **Run it a second time: it must rewrite 0 files.** A
   recipe that is not idempotent on its own output is not finished.
5. **Clean the fallout with the driver's `fix` mode**, never `clippy --fix`:
   `… --example codemod -- fix <package>…` applies rustc's machine-applicable
   suggestions to a fixpoint and judges each unused import in BOTH builds, so
   an import only `#[cfg(test)]` code uses is gated, not deleted (the failure
   `clippy --fix` causes). It applies nothing over a build with compile errors.
   Then `cargo fmt`.
   **Exclude files with a second compilation context.** A file `build.rs`
   includes by `#[path]` (`mutation_markers.rs`) is compiled outside the crate,
   so a `crate::` path there is an edge the layering gate catches.
6. **Keep the recipe, and test it.** The primitive, the recipe and a test of
   the recipe on a decoy fixture all stay; `batten-codemods`' `codemod` example is the one
   driver every recipe shares.
7. **Gate the regrowth.** A migration without a gate decays. Add a
   `non_increasing` ratchet row in `batten.toml` counting the retired shape
   over the migrated glob, so the next write that reintroduces it is refused
   at the call.

## What it can see, and what it cannot

The matcher compares **spellings**, per file, with no name resolution:

| case                                        | seen                  |
| ------------------------------------------- | --------------------- |
| `fs::read(p)`, `std::fs::read( p )`         | yes                   |
| `assert_eq!(fs::read(p)…)` (macro argument) | `redirect_calls` only |
| `use std::fs as f; f::read(p)`              | no                    |
| `use std::fs::read; read(p)`                | no                    |
| a path a macro builds from pieces           | no                    |

The compiler resolves names in macro arguments only after expanding them. The
semantic route is rust-analyzer's own: load the workspace with
`ra_ap_load_cargo` and match with `ra_ap_ide_ssr`
(`std::fs::read($p) ==>> crate::fsio::read($p)`), which matches by resolved
item and maps hits in expanded macros back to source tokens. It costs seconds
of workspace load and still abstains where a macro synthesises the path. Reach
for it when the spelling remainder is large or aliased; for a remainder of a
few, read them.

## Doing it badly

- **One Edit per site** "to be careful": slower, and it proves no count.
- **`sed` over the tree**: hits comments and strings; the fixture exists to
  show this.
- **Trusting a zero without reading the remainder**: the grep's blind spots
  are the codemod's.
- **A one-off driver deleted after its run**: the migration is lost, and the
  next consumer making the same move writes it again. Save it as a recipe.
- **Landing without the ratchet row.**
