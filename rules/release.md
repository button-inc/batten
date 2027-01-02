---
batten:
  governs:
    paths:
      [
        "release-plz.toml",
        "CHANGELOG.md",
        "install.sh",
        "action.yml",
        ".github/workflows/release*.yml",
        ".github/workflows/auto-release-land.yml",
      ]
---

# Release path

**`main`'s engine pin, `install.sh` and `action.yml` only ever name a release
that is published, immutable, complete and verified** (CLOUD-2033), under every
way `main` can be written — one process, a gate at each step.

- **P1. Only the release PR changes the pin and version, and nothing else.** A
  release head differs from its merge-base only in `Cargo.toml`, `Cargo.lock`, a
  `CHANGELOG.md` and the `engine` line of `batten.toml`. It is always graded by
  `main`'s code: `ci` builds the trunk beside the head (`git worktree add
trunk-predicate origin/main`) and grades the PR's HEAD SHA, never the
  synthetic merge ref.
- **P2. `release-path` is the server-side gate.** One commit status, posted
  only by `batten release path <sha> --post` (**G2**) — from `ci`, from `land`,
  and once from the release guard's seeding. Success means the pin is inherited
  from the merge-base, or the head is release-shaped and pins a release **G1**
  (`batten release verify`) verified as published, whose tag commit is in the
  head's history. Until the server requires it, `ci` runs it with `--seal`,
  which fails `final` on an unverified pin.
- **P3. The release path itself.** Every writer of `main` runs in one
  `concurrency: main-writer` group with `queue: max`, and every lander and the
  cut first runs `batten release in-flight`, the freeze. The **cut**
  (`auto-release-land.yml`) runs only when the release guard's `settings` job is
  green: it bumps an unusable version (`batten release bump-unusable`) and
  stops, or runs `batten release cut` — discard any stale draft, draft vX at the
  release head, dispatch `release-artifacts.yml` with that tag and sha. Build
  legs upload only through `batten release guard`. `land` decides its branch
  with `batten release land-state`, verifies the draft, publishes it as a
  non-latest pre-release, posts `release-path`, fast-forwards `main` with
  `RELEASE_PLZ_TOKEN`, then marks it latest and records it in Linear. `cleanup`
  discards a draft only when a BUILD job failed. Every deletion is
  `batten release discard`.
- **P4. Failure costs a version number, never safety.** Before publish: the
  draft and its tag are deleted and the version is reused. After publish: a
  non-latest immutable pre-release nothing pins; "Re-run failed jobs" resumes it
  while `main` is behind it, and landers hold for it. A burned version is bumped
  past.
- **P5. Installers resolve a pin, never latest.** `install.sh`:
  `BATTEN_VERSION`, else the named ref's pin, else the pin of the repository it
  runs in, else `main`'s. `action.yml`: the pin at its own ref.

The gates: **G1** `release verify`, **G2** `release path`, **G3** the
`release wire wrong` clauses of `policy/ci-parity.rego` over the workflow shape,
**G4** `release-guard.yml` — `batten release settings`, hourly, over the items
`release_guard::owed` names.
