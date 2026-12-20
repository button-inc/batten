---
batten:
  governs:
    paths: ["mise-tasks/**", "tests/*.bats", "mise.toml"]
---

# Shell gates: retire whole or leave alone; fail closed by hand

**A governed shell gate has two landable shapes, and there is no third.**
`mise-tasks/` programs and `tests/**/*.bats` suites are a retiring layer.
`policy/shell-retirement.rego` is the authority; it refuses an EDIT, which no
other sensor sees (`bash-surface-not-growing` counts programs,
`bats-tests-not-deleted` counts cases, and an edit changes neither).

1. **Retire it whole:** delete the program AND its suite, land the predicate as
   a `policy/*.rego` module plus a `crates/batten/tests/*.rs` tier, write one
   `conserves` arm per deleted path, and drop the gate from `$MUTANT_GATES`.
2. **Leave the file alone.**

`shell edit refused` declares one route, `rule read first`, with no override and
no `bypass_env`, by design. A plan whose row "edits `foo.sh`" has not found a
blocked row; it has found a row in the wrong shape. Re-scope it to a retirement
or leave the file alone. Do not conclude the ratchet needs changing.

**"Governed" is asymmetric.** For an edit the module reads the file and
classifies by content (`governed_at_head`: a `mise-tasks/` path with a shebang
or `#MISE description=`, plus any `.bats` under `tests/`). For a deletion there
is nothing to read, so `governed_when_deleted` classifies by path and is wider.
A nested or extensionless program is ungoverned for edits and governed for
deletion. Read the predicates in the module, never a glob copied into prose.

**A retirement owes one arm per deleted path** (a program and its suite are two
rows), each naming a policy surface and a compiled-binary test. A dying suite's
declared `# subject:` still standing at head is named too: a surviving subject no
arm mentions is a program left alive and untested.

**The policy surface, in this order — a default, not a menu:**

1. **Consumer module** where the predicate names this repository's facts
   (roster, branch names, tracker keys, path conventions); deny-only.
2. **Preset** where it stays generic once those facts move into `batten.toml`
   (`rules/policy-modules.md`, "Module or preset").
3. **Engine source** for mechanism only — a parser, a projection, a fact, a
   verb's behaviour; never a judgement naming a consumer fact.

The pressure runs toward the core (0 of 725 landed arms name a preset; 113 name
engine source), so **an engine-source arm declares which it is**: `kind:verb`
(widens the command surface) or `kind:mechanism`. `shell port unnamed` refuses
only an engine-source arm without it; it never refuses a verb.

```
// carried: mise-tasks/ready-lint.sh crates/batten/src/ready.rs kind:verb crates/batten/tests/it/ready.rs
```

**One edit is admitted:** `only_drops_a_retired_reference`, a sibling file
cleaning up after a path the same change retires, through
`admitted_addition` (5 arms): a truncation, a path or invocation repointed at a
declared successor, a retired name dropped from a list, a bare variable dropped
from a declaration.
The module is the authority on each.

## Task bodies do not run under `set -e` — fail closed by hand

A `shell = "bash -c"` body in `mise.toml` runs every line whatever the previous
exit status. A task declaring no `shell =` gets `-e`, so there a failing command
stops the body; a `run` array stops at its first failing step and is the shape
to reach for first. Read the declared shell before reasoning about a body.

**A gate step that cannot run must exit non-zero and leave no receipt.** Prefer
`if ! cmd; then echo "::error:: …" >&2; exit 1; fi` over a bare call. A fetch
feeding later lines is the classic false green: a failed fetch compares a stale
ref to itself and writes a receipt a later gate honours.

**A property of the commit belongs in the gate; a property of the world belongs
on a clock.** A gate whose verdict comes from a remote API and a write tests
upstream, not the commit (`lock-complete` is the pure gate; currency runs in
`.github/workflows/lock-currency.yml`). A task needing several guards belongs in
`mise-tasks/` with `set -euo pipefail` and its own suite.
