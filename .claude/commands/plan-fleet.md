---
description: Dispatch sibling sessions over the ready queue in bundles, each planning then landing its own chain
---

Dispatch a fleet of sibling sessions over the ready queue. Each gets a **bundle**
— an ordered chain of dependent tickets — which it plans and lands one
ticket at a time.

`$ARGUMENTS` may name tickets or bundles. If empty, compute the frontier
yourself as described in step 1.

The model this implements is `mem:workflow/agent-fanout`. Read it before
deviating; this file is the procedure, not the reasoning.

## 1. Compute the frontier, do not guess it

- Pull the `Todo` column, and `In Progress` for what is already claimed.
- A ticket is dispatchable only if `blockedBy` is empty **or** every blocker has
  landed. Do not infer readiness from the column alone — a blocker added after
  promotion still holds.
- Pipe the active columns' payloads to `batten board check` rather than
  eyeballing the graph.
- You do **not** need perfect global knowledge before dispatching. Each child
  runs `mise run claim-check` per ticket and skips what is not pullable, so a
  mis-sequenced bundle degrades to a skip rather than a collision. Push the
  dependency check down to the gate; that is what it is for.

## 2. Subtract what is already spoken for

Three independent sources, all necessary:

- `list_sessions` with `mine: true` — a **non-archived** session whose title or
  branch names a ticket intends it. Archived sessions do not.
- Open PRs, and their **file lists**
  (`git diff --name-only origin/main...origin/<head>`), not their titles.
- `In Progress` assignees on the board.

## 3. Bundle by dependency, and order within the bundle

Group tickets into chains by real dependency: tickets whose work builds on each
other go to one session, in order.

Order within a bundle by real dependency, cheapest-enabling-first: the ticket
that makes the next one's gate exist goes first; the ticket that replaces what
an earlier one fixed goes last. Say in the prompt _why_ the order is what it is,
so the child does not silently reorder it.

**Never partition files between sessions, and never tell a session which files
it may not touch.** Sessions sharing a branch or a tree is the normal case: a
conflict is met on a rebase and resolved there, inside the commit that caused it
(`rules/commits.md`), by the session that meets it. Ownership rules, "ask the
parent before touching a shared file" and collision-avoidance planning cost a
model turn every time; a conflict costs one only when it happens.

Report what you held back and why. A silently dropped ticket reads as "the queue
was empty" when it was not.

## 3b. Choose the bundle's PR shape, and say which in the prompt

Two shapes are sanctioned. The per-ticket loop below is the default; **one PR
for the whole bundle** is the other, and it is practised here rather than
hypothetical — PR #385 landed CLOUD-494 → 493 → 492 as one PR, three commits,
one land, and the dependency-automation bundle (CLOUD-593 → 655 → 657 → 658 → 661) is the second instance. Until CLOUD-661 neither this file nor
`mem:workflow/agent-fanout` admitted the second shape existed, so every time it
was chosen it read as a child going off-script and the next dispatch re-derived
the reasoning from nothing.

**The criterion, so the choice is not taste.** CI matrices scale with readied
heads: one PR is one matrix, N PRs are N.

- **One PR per bundle** when the bundle is a single unit of build work — its
  each ticket's gate or config is what the next one
  extends, and none of them is worth landing without the others. `agent-fanout`
  already argues this for the rebase cost ("amortises several commits over one
  rebase cost instead of paying that cost per ticket"); the matrix is the same
  argument one step further, and CLOUD-596 measured what a readied head costs
  here.
- **One PR per ticket** when the tickets are independently useful — each is
  worth landing alone, and holding one back behind another's failure buys
  nothing.

**Three costs of the one-PR shape, none of them a reason not to choose it and
all of them things a child must be told:**

1. **The board reports N units of work for one contender.** `batten board check` counts
   issues In Progress, so a five-ticket bundle reads WIP 5 against a cap of 6.
   Nothing in tree binds a ceiling to that count, so it is a reporting artifact
   rather than a refusal — CLOUD-502 measured it, and is Canceled, so a reader
   who meets the artifact finds no explanation unless it is here.
2. **The branch must be KEYLESS, and nothing checks that it is.**
   `closing-key-check` passes on the first closing key it finds (CLOUD-527), and
   `mem:workflow/board-states` measured branch-name precedence beating the PR
   body — a branch naming one issue moved that issue and left the others
   untouched. So name the branch for the domain (`claude/<domain>-bundle`), close
   every key in the body, and check the board after the merge.
3. **One failure holds the batch.** CLOUD-344's finding about grouped Dependabot
   PRs applies unchanged: a red on any commit holds the whole set.

## 4. One `create_session` per bundle

Call the Claude Code Remote `create_session` tool with
`source_url: https://github.com/button-inc/batten`, `model: opus`, `effort: low`,
and, for a campaign whose sessions share one branch, `source_revision` and
`outcome_branch` both naming that branch. Add tags `["batten-bundle", "ready-queue-<YYYY-MM-DD>"]`,
and a title of the form `BUNDLE <domain> — CLOUD-<a> → CLOUD-<b>`.

**Whether to pass `permission_mode: "plan"` is a property of the DISPATCH, not
of the bundle.** The same bundle takes opposite answers depending on whether a
human is standing by, so the choice is made per dispatch and not once per
ticket — and for an interactively-driven fan-out the answer is `plan`. Someone
steering a campaign is standing by by construction, and the approval prompt is
the cheapest review point there is: it arrives before any tokens are spent
building, where a review of the finished branch arrives after. Reach for
`default` or `auto` only when the dispatch is genuinely unattended — nobody
watching, nobody to approve — and not because waiting on an approval is
inconvenient. Unattended, plan mode is no free extra gate: one child parked 91
minutes on `AskUserQuestion` for no commit, branch or PR.

**Name the mode explicitly. It is not inherited, and passing a value does not
guarantee getting it.** Measured 2026-08-19, one account, one environment,
dispatching CLOUD-703's six bundles:

| dispatcher mode | passed    | child came up                                                          |
| --------------- | --------- | ---------------------------------------------------------------------- |
| `auto`          | omitted   | `default`                                                              |
| `plan`          | `auto`    | refused at the call — "requires the parent session to be in auto mode" |
| `plan`          | `default` | `plan`                                                                 |
| `plan`†         | omitted   | `default`                                                              |

† Measured 2026-10-03 (CLOUD-2088). The dispatcher's `ExitPlanMode` had been
approved, and its own tools ran unrestricted. But `get_session` with no
`session_id` still read `permission_mode: "plan"`, with `permission_mode_seq`
unchanged from before the approval. `create_session` with `auto` was refused
three times on that record.

**THE DISPATCHER'S MODE IS THE SERVER'S RECORD, NOT WHAT YOUR TOOLS LET YOU DO.**
Approving a plan does not move that record. So before you put a mode to the
owner, read your own mode with `get_session` and no `session_id`, and offer only
modes that record can reach: `auto` only when it reads `auto`. Asking the owner
to pick `auto` from a session the server holds in `plan` is a false choice. The
owner answers, the call is refused, and the answer is wasted. If the owner wants
`auto` and the record reads otherwise, say exactly that in the question: they
switch this session's mode selector to Auto, and then you dispatch.

No single rule fits all four rows. Omission does not inherit the caller's mode
(row 1), and a value below the caller's is not honoured either (row 3) — so the
reachable set is bounded by the dispatcher's own mode at the moment of the call,
which drifts as plan mode is entered and left. **Read the child's mode back
after the call** rather than assuming the parameter took, and dispatch from the
mode you want the children to run in. Omitting it cost exactly this: five wave-1
bundles came up `default` and ran to landed without their plans ever reaching
the owner supervising the campaign.

Reasoning in `mem:workflow/agent-fanout`; measurements on CLOUD-672 and
CLOUD-728.

**`model: opus` and `effort: low`, both, every time.** `policy/dispatch-tier.rego`
admits only that pair and refuses a call that omits either: measured
2026-12-01, a `create_session` with no `effort` was refused `call open wrong`,
and the same call with `opus` and `low` was admitted.

**The prompt is this form and nothing more**, identical for every session but
the key. The dispatch brief lint (`crates/batten-base/src/brief.rs`) decides a
prompt, and a prompt is its five labelled sections. The `row:` line names the
one row the session builds; `dispatch row unready` refuses the call unless that
row's last read was Ready and the `groom` skill ran over its current
description (CLOUD-2965).

````
row: CLOUD-NNNN
Identifiers: CLOUD-NNNN
Scope: the row
Instructions: AGENTS.md
Read: nothing
Check:
```
mise run land
```
````

### How a child edits beside its own live lap

A held lap refuses writes to
the checkout. The child keeps working in a shared clone in its scratchpad,
spelling every path as a literal absolute path, one git command per call.
Measured on CLOUD-2888's port, where all four were admitted during a held
lap:

```sh
git clone --shared /home/user/batten /<scratchpad>/cp
git -C /<scratchpad>/cp remote set-url origin https://github.com/button-inc/batten
git -C /<scratchpad>/cp fetch origin <branch>
git -C /<scratchpad>/cp checkout -B <branch> FETCH_HEAD
```

**Before the first commit in the clone, copy the checkout's identity.** A
shared clone has no local config, so it takes the container's global
config: the vendor identity, with signing on. `identity_deny` and the
signing-posture check refuse every commit made with it, and five commits on
one bundle had to be rewritten (CLOUD-2888). Run the two repair verbs in
the clone; `commit name refused` refuses a commit there until they have
(CLOUD-2976):

```sh
cd /<scratchpad>/cp && batten attribution identity
cd /<scratchpad>/cp && batten attribution signing
```

The hold places a call by the repository it targets. A path it cannot
place is held: one given through a shell variable, `$(...)`, `~` or a
relative name.

## 5. Verify, then report

`get_session` on at least one child until it reaches `RUNNING` with a
`task_summary`. `PENDING` only means the container is provisioning.

Then report the fleet: bundle, domain, tickets. Do not idle waiting — the
sessions outlive the turn.

## What bounds the fleet

**Not the re-verify rate.** `land` laps unattended — a fast-forward refusal
rebases and re-verifies with no model turn — so a moved base spends CPU and
wall-clock, both free here, and zero tokens. Re-verifying is the loop working,
and throttling the fleet to avoid it optimises against a cost that does not
exist.

Three costs are real, and each has its own control:

| Cost                                 | Control                                             |
| ------------------------------------ | --------------------------------------------------- |
| a rebase **conflict**                | resolved on the rebase by the session that meets it |
| **CI minutes** on a run `main` voids | the `land-lock` lease — `mem:workflow/landing-loop` |
| **CI minutes** per readied head      | the bundle's PR shape — step 3b                     |
| **tokens**                           | bundles, and `land` lapping without a model turn    |

So the objective is pace of landed work per token, not collision avoidance.
There is exactly one coordination primitive — `land-lock`, a CAS lease on
`refs/heads/batten-land-lock` that `land` acquires before the ready/push pair,
so the draft→ready transition that spends the CI bill happens inside the hold.
It decides **who goes first and nothing more**: bounded to the holder plus one
admitted successor, regardless of how many sessions are dispatched. Everything
else stays CSMA/CD — detect, back off, retry, keep the medium saturated.

Do not build a second admission authority on top of it, and do not "repair" it
back to an unlocked loop: `mem:workflow/landing-loop` is the one place its
semantics live, and it records which of its shapes read as breakage from an old
clone. What the lease does not yet do — keep the queue warm across a merge,
stop a loser starving — is CLOUD-369's residue, not a gap to fill here.

`mem:workflow/agent-fanout` carries the fan-out measurement.
