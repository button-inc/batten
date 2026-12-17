# Policy evaluation: compiled, cached policy inside the hook's time budget

Read when: changing how a policy decision is evaluated, the policy engine or its
vendored copy, or the hook's time budget.

## Requirement

A hook decision is evaluated from policy that was compiled once and cached, so a
hook call answers within a 10 ms median target and a 100 ms 95th-percentile
ceiling.

## Choice

regorus, embedded in the engine, evaluating its compiled bytecode (RVM). Compiled
programs are cached on disk, keyed by their content and by the engine build
(`crates/batten/src/policy.rs`).

## Stands on

`regorus`

## Not demanded

- Vendoring. The vendored copy carries three evaluation-cost patches
  (`vendor/regorus/BATTEN-CHANGES.md`); it goes when upstream has them.
- regorus rather than OPA or another engine. The requirement is compiled
  evaluation, in process, inside the budget.

## Why

- Caching is what the budget rests on. First hook call in an empty state
  directory: 178 ms median. Calls two to six: 34 ms median (2026-12-17, five
  repeats, the engine's `adjudicate` verb over the hook fixture). How much of the
  gap is compiled policy and how much is cached facts was not measured.
- The vendored patches cut instructions on the vendor file's own fixture from
  1,393.7 M to 832.2 M (its figure, not re-run).
- Alternatives a 2026-12-17 search found as classes: a policy language with fixed
  effects and a validator; rules written in a general-purpose language; rule
  bundles with a manifest. None was measured on this tree, and no measured failure
  of the present engine asks for one.

## Built and not built

- Built: the embedded engine, the on-disk cache of compiled programs, the vendored
  patches.
- Not met: the 10 ms target. A warm call measured 34 to 40 ms (2026-12-17).
- Not built: a switch that turns only the compiled-program cache off, so the
  cache's own share cannot be measured.

## Revisit when

- The three patched files equal upstream's: drop the vendored copy.
- A hook call meets the target and the ceiling with the compiled-program cache
  off: caching is no longer the reason for the choice.
- Another engine evaluates this tree's bundle in process inside the budget, shown
  by the `path measure wrong` rule on a branch.

## Check

- gate: path measure wrong

Owed: the count of keys built per evaluation equals the size of the compiled
bundle's read set (`mem:doctrine/design-invariants`, item 3).
