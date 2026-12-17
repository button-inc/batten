# Crate layout: one public entry-point crate, cut the way gix cuts

Read when: adding a crate, moving a module between crates, or adding a lint.

## Requirement

One public entry-point crate. Beneath it, crates are cut the way gix cuts its
workspace, for three purposes:

1. lint rules can differ per crate;
2. compilation is faster;
3. dependency cycles are fewer.

## Choice

Nine packages under `crates/`. `batten` is the entry point.

## Stands on

## Not demanded

Nothing is recorded here yet.

## Why

- `mem:core` said "Single workspace crate". The tree has nine packages, so that
  sentence was wrong and is corrected with this record.
- At `ba6c13604` the entry crate holds 81% of the workspace's non-blank lines
  (2026-12-17 census). The cut has started and most of the code is still above
  it.
- One crate, `batten-ambient`, declares its own lint tables. The other eight
  inherit the workspace's. Purpose 1 is met for one crate.
- Build time per crate has not been measured, so purpose 2 has no number yet.

## Built and not built

- Built: nine packages; a gate on which package may reach which; a gate on
  forbidden edges between modules.
- Not built: lint tables in the other crates; most of the entry crate's modules
  moved beneath it.

## Revisit when

A cut makes a clean build slower, by the pinned toolchain's own timing report.

## Check

- gate: crate reach wrong
- gate: layer place wrong

Owed: a check that each crate declares the lint rules its purpose needs.
