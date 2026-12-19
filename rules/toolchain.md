---
batten:
  governs:
    paths:
      [
        "mise.toml",
        "mise-tasks/**",
        "hk.pkl",
        "tests/*.bats",
        ".github/workflows/*.yml",
      ]
---

# Toolchain: mise, the declared hooks, and the parts

**Binding on every workshop edit:**

1. **Use mise for everything** — tools via `[tools]`, env via `[env]`, commands
   as `[tasks]` run with `mise run`; never a bare `cargo`/`export`/one-off
   install, so CI, hk and your shell run byte-identical commands.
2. **Provisioning is `batten.toml`'s rows, not a script's.** The `[[hook.handler]]
on = "session-start"` rows ARE the sequence: declaration order is running
   order, each row declares its `timeout_ms`, `doctor` asserts the result. Add a
   step as a task and a row, never inside an existing task's body
   (`crates/batten/tests/session_provisioning.rs`).
3. **No new mechanism goes into a harness's own directory.** `batten.toml` is the
   authority and `batten hook` the one entry; a capability under `.claude/`
   exists for one harness and is invisible to the rest. A harness offering no
   spelling must read as unanswered, never as absent-and-fine.
4. **The subject decides between a hook and a verb.** A hook mediates a call to
   someone else's tool, and where a host spells it differently or never sends
   it, the gate passes silently. **Where the subject is the agent's own conduct,
   land a batten verb and read its store** (`batten record plan`, refused empty
   by `policy/plan-complete.rego`). A gate over one harness's own tool belongs
   in that harness's preset. Absence is a reading: `hook::PlanTools` tells
   `Surveyed(&[])` from `Unsurveyed(owner)`.
5. `fmt` remains the formatters-only subset; the gate and its formatters are
   `rules/toolchain/gate.md`.

## BRANCH FIRST, THEN CLAIM ONCE

The claim receipt is minted on `claim check`'s pullable path, keyed by the
branch checked out at that moment, so two orderings fail in opposite
directions:

- **Claim, then branch.** The receipt is minted against the branch you stood on;
  `git checkout -B` moves you off it and the first edit refuses `receipt read
missing claim branch claim-needs-receipt`, the receipt stranded on a branch
  nothing will land.
- **Claim twice.** Before the branch names the key, a second run reads your own
  moved row as held and refuses `not-todo`. Once a commit on `origin/main..HEAD`
  names the key, or the branch's open PR is the row's only live PR, the row is
  this branch's claim and the run mints. `--takeover` against oneself is never
  the route.

Branching writes only under `.git`, which `claim-needs-receipt` never judges, so
the order costs nothing: branch, `claim-check` ONCE, then move the row and
assign yourself. **A branch is one claimant however many sessions push to it**:
a second session in a fresh container runs `claim-check` once and mints. A row
another branch's PR holds still refuses. `policy/claim-order-is-stated.rego`
holds AGENTS.md to the order and this file to both directions.

## The parts, by what each governs

| Part                             | Governs                                       |
| -------------------------------- | --------------------------------------------- |
| `rules/toolchain/shell-gates.md` | shell programs and suites; task bodies        |
| `rules/toolchain/landing.md`     | the lap, receipts, CI waits, latency budget   |
| `rules/toolchain/gate.md`        | hk, formatters, the lint/fix/fmt task layer   |
| `rules/toolchain/guards.md`      | what the engine mediates and what it does not |

Deeper detail: `mem:toolchain-and-hooks`.
