---
batten:
  governs:
    paths: [".claude/settings.json"]
---

# Guards: what the engine mediates, and what it leaves to you

**The engine is the one hook entry** (`batten adjudicate --harness <host>`),
reading `batten.toml`'s `mediated_call` rows, invoked directly by every harness.
`batten.toml` and the host's settings are the authoritative lists; never restate
a count here. A missing binary fails open at hook time, so setup installs it
(`batten engine install`, the release the pin names) and a failure surfaces at
provisioning. Silence means it is mediating.

**What the engine carries, by row:** the `gh` lifecycle (`gh pr merge`,
`gh pr checks`, `gh run watch` and a hand-typed `/fast-forward` are refused,
naming the task; reads pass); the protected-path gate over write tools and every
write-shaped command segment (`.serena/memories/**` names the Serena tool to use
instead); PR naming (`requires_key` on the `gh pr create`/`ready` rows, evidence
from the command, branch or commit subjects); the three verdict-discarding
shapes (`verdict-not-discarded`: a verdict-bearing command piped to a pager or
filter, followed by `;` or `||`, or detached with `nohup`/`&`; `&&` passes); a
foreground `sleep`, a backgrounded `sleep` with no `until`/`while`, a `git commit`
that cannot obtain a message, and a `cargo` weaker than the declared task's argv;
the spawn's prompt size (`prompt measure wrong`).

**A refusal's way out is read off the refusal.** `batten policy explain
"<class>"` on the CLASS token lists its routes; where one is an override, `batten
override request` then `batten override spend` is the recorded way through, bound
to the row at the current commit. No environment variable silences a protected
class.

**Tree rows, never on a mediated call:** a mediated-call kind may not spawn
(`rules::tests::no_mediated_call_kind_spawns_a_process`) and a round trip per
tool call breaks the latency budget. So the duplicate-claim race is the
`claim-not-raced` row under `verify` (a key claimed by another open PR refuses;
`claimed-keys` is the one authority on claiming), and `deferral-check` stops a
lap whose PR paragraph says `judgement call` with no `CLOUD-*` key in that same
paragraph.

**Rows this branch filed are priced** (`policy/filed-here.rego` over a
`[[recorder]]`): `filed-unrefined` refuses a created row stored `unready`;
`filed-over-own-diff` refuses filing over the branch's own diff, except a row
the PR closes, one predating the branch's base, or one whose §1 names none of
the diff. Comments are never gated.

**Claims are keyed by branch** (`claim-needs-receipt`): a write inside the repo
and not git-ignored refuses while the branch has no claim receipt. A branch
carries as many claims as it has rows. Scratch work is excluded structurally
(ignored, out-of-repo and `.git` paths, detached HEAD). The remedy is `claim
check`, or `--takeover` for a row this same work already holds.

**The end of turn is `batten hook` at `Stop`**, emitting at most one nudge:
the completion reading first (work that exists only in this container), then
`policy/stop-posture.rego`, then the consumer's `stop` handler rows. Its channel
is `additionalContext`, never a deny; an empty answer is an answer.

**Contract drift** is reported at `SessionStart` and each `PostToolBatch`: the
`[contract] tracked` globs hashed per session, reported once per change-set,
pointer-only (paths and a count). It has no hatch: an advisory refuses nothing.

**Not mediated, so self-enforced:** `ExitPlanMode` and `AskUserQuestion` are not
held for occupancy (one unvalidated remedy was removed); idle handoff turns still
risk a reclaim. The board gates are pure functions of piped `get_issue` payloads
(`batten ready lint`, `claim-check`, `batten board check`, `--refs`,
`landed-check`), since no tracker credential exists in a hook. `batten
attribution` refuses vendor identity, co-authorship-form model identity, vendor
session URLs and marketing formulas in produced commits (`[attribution]`).
