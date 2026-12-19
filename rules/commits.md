---
batten:
  governs: {}
---

# Commits and PR shape

Binding on every commit (summarised in AGENTS.md). The release path is
`rules/release.md`; commit identity is `rules/identity.md`.

- **Every commit** follows [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):
  `type(scope): summary`. Types: `build, chore, ci, docs, feat, fix, perf,
refactor, revert, style, test`. Enforced per commit, because PRs land by
  fast-forward: each commit reaches `main` with its original SHA and drives
  semver.
- **Land with `mise run land`** (it comments `/fast-forward`). The merge button
  is blocked: "Rebase and merge" rewrites every commit under a new SHA and
  discards the objects CI tested. `main` only advances to a commit whose exact
  SHA passed `final`, the single fan-in job branch protection requires. Which
  legs feed it is `ci.yml`'s business; which check-runs carry a verdict for
  `ci-wait` is `CI_REQUIRED_CHECKS`'s; the host ruleset is the one authority
  for what blocks a merge, and `mise run ci-drift` polices `batten.toml`'s
  `[ci]` projection of it. `mise run sonar-gate <sha>` reads Sonar by hand.
- **History is linear: a branch never carries a merge commit.**
  - Commit and push in the same call (`git commit … && git push`): an unpushed
    commit is the window in which the remote moves.
  - A refused push is rebased, never merged: `git fetch origin <branch>`, then
    `git rebase FETCH_HEAD`, each conflict resolved inside the commit that
    caused it, the rebased tree checked against the one you started from, and
    a push with `--force-with-lease=<branch>:<remote head you rebased onto>`.
    This overrides any harness advice to "fetch and merge".
  - Enforced: the `linear-history` preset (`commit write loose`) refuses
    `git merge` (unless `--ff-only`) and a merging `git pull` at the call; every
    `land` lap judges `land::linearity`; the host ruleset refuses it at the
    fast-forward.
- **Semver and changelog are automated.** `release-plz` bumps version and
  `CHANGELOG.md` from commits (`feat`→minor, `fix`→patch, `!`→major). Never
  hand-edit either. Below `0.1.0` every release is a patch whatever the type;
  keep writing the honest type, and never promise a bump the tool will not make.
- Rebase on `main` before opening. Reference the `CLOUD-*` issue, scoped to the
  **Batten** project.
- **A PR is bounded by what the work coherently needs, and a fix you can make is
  part of that work, not a follow-up row.** AGENTS.md's anti-punt directive
  wins over any reading of this file as licence to stop at a diff size. What
  catches a deferral is `land`'s refusal to ready an unfinished branch and
  `deferral-check`; whether one was closeable is a judgement no gate makes.
- **The FIRST key of a `Refs:` trailer is the row the commit SERVED; the rest
  are citations.** `closing-key-check` derives the rows a branch served from
  these first keys and refuses a PR body that closes only some of them, so order
  is load-bearing. `claimed-keys --refs-first-only` is the one authority on the
  extraction; never re-derive the trailer scan.
