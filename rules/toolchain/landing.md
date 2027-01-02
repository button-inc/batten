---
batten:
  governs:
    paths: ["mise-tasks/**", ".github/workflows/*.yml", "mise.toml"]
---

# Landing: the lap, its receipts, and what done means

**Done is `main`, by fast-forward, CI-confirmed** (Definition of Ready & Done).
Green and pushed is In Progress; a draft PR is In Progress. A harness hook asking
to "commit and push" is about surviving a reclaim, not about done: `git status
-sb` showing `ahead`, or a PR in draft, means the work has not landed.

**`land` drives the whole loop.** `main` advances constantly and the
fast-forward bot refuses a branch that is not a direct descendant; that refusal
is the design. A lap is fetch → rebase → `verify` → `verified` → push → `ci-wait`
→ `/fast-forward` → read the answer, and a refusal starts the next lap. Every lap
re-verifies because a rebase mints a new SHA. The only stop is a conflicting
rebase. A red step exits non-zero: fix it and run `land` again. No lap is
counted, no wait timed; `verify`/`verified`/`ci-wait` are per-lap calls in the
body, not `#MISE depends`, because a dependency runs once. Never batch the steps
by hand to "close a window": batching removes no refusal and makes laps bigger.

**A lap's wait is a race.** `ci-wait` ("is this SHA green") runs beside
`main-watch` ("is it still landable"); whichever answers first decides, and the
next push cancels the stale run through the workflows' `concurrency:
cancel-in-progress`. A red run re-drafts the PR, so no further push buys a run
while you fix locally. `ci-local-parity` holds the economies: no job on a draft,
every `pull_request` workflow supersedes its own runs, no job before the landing
lease authorises the branch, and every task CI runs is one `verify` runs.

**Expensive steps answer from per-step receipts** (`[[step]]` in `batten.toml`;
`crates/batten/src/step.rs`; `tests/it/step_receipt.rs`): keyed by input blob
ids, each declared tool's version output, any `--arg` and the command. Same
inputs ⇒ same verdict, so a hit skips the step; a key that cannot be computed
runs it; under CI the cache neither hits nor records. Wrap a step only when its
cost dwarfs the engine call and a row can NAME everything its verdict reads.

**`ci-wait` judges a named required set** (`$CI_REQUIRED_CHECKS` in
`mise.toml [env]`, also read by `land`'s `graded_runs`), each name by its latest
run (`started_at`, then `id`). Green is at least one required check graded, none
skipped, none pending; absent is not skipped (a path-filtered workflow produces
no run). An external analyzer stays out of the roster: it is no job, so `needs:`
cannot reach it. Polls are conditional (`If-None-Match`; a 304 costs no rate
limit). Never pipe these into a pager or follow them in a `;`/`||` list: each
discards the verdict and the exit status.

**A rebase or fetch that touches the instruction surface is a re-read trigger.**
Instruction files and hook wiring are session-start snapshots; re-read what
changed before the next lifecycle step. `contract drift` announces it at the
next batch boundary.

**`ready-guard`** refuses `gh pr ready` unless `verify` and `linear-check` both
passed on this exact HEAD; each receipt is keyed to the commit, and
linear-check's records the `origin/main` it checked, so an amend, rebase or
moved `main` invalidates it. `linear-check` fetches with an explicit
`+refs/heads/main:refs/remotes/origin/main` refspec and deepens a shallow clone
first. `mise run gh-preflight` probes a token's claims before a task is blamed
for an unrelated 403.

**Invocation latency** is an absolute budget (`perf-assert`'s `BUDGETS`, which
the README column is held against) and a ratio against the merge base
(`perf-pair`, `perf-compare`; `perf-gate` is what `verify` calls and a CI job
also runs). Instruction counts decide (cachegrind; threshold 1.30, noise floor
1.001, re-measured with `mise run perf-pair -- --null`); wall clock is printed
and decides nothing. `perf-gate` exits clean when no crate source, manifest or
lockfile changed. The trunk series records daily from `main` into
`refs/notes/perf`, never on a push to `main`.
