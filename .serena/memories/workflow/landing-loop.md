# The landing loop, and why its shape looks like breakage from an old clone

Read this **before** changing anything under `mise-tasks/land.sh*`, `ci-wait`,
`main-watch`, `checks-green`, or `tests/land*.bats`. Three things here read as
defects to an agent on a clone that predates them, and each is the change:

- **a lease held by a live process**, not a file the tree owns;
- **a raced wait with no wall clock anywhere** — no timeout, no cap, no deadline;
- **verdicts that refuse to answer** rather than guessing (exit 3 is a real answer).

Repairing any of them back is the regression. Four gates now refuse the repair,
listed at the bottom with their bypasses so a refusal can be told from a defect.

## The lap

fetch → rebase → `verify` → `verified` → push → `ci-wait` ∥ `main-watch` →
`/fast-forward` → read the answer → lap.

**What the lap is FOR, before any of its mechanics: landing is fast-forward and
PRESERVES the sha**, so the runs that went green on the pushed head _are_ the
runs on trunk and CI never runs twice. The lock is therefore the **linearization**
mechanism — it exists to keep CI saturated with only green matrices on the
critical path — and **speculation is pipelining**, not opportunism. The holder
does NOT land by rebase; PR #934's body and commit `3a18fb5`'s message both claim
it does and both are wrong. Full architecture, metrics and the consensus
reasoning: `mem:decision/landing-architecture`.

A refusal is **the design working**, not a failure. Each lap rebases onto a
little more landed work, so conflicts arrive one small resolvable increment at a
time; batching laps removes no refusal and only makes each one bigger. An agent
that infers "a race I keep losing" and wraps the loop in bespoke retry is
optimising against the design — measured, CLOUD-238.

`LAND_MAX_LAPS` is a **count** of laps, `LAND_LOCK_MAX_WAITS` a count of lease
turns lost, `LAND_ANSWER_MAX_UNKNOWNS` a count of unreadable bot answers. None is
a clock. A hang is fixed by an exit condition that can fire; a wall-clock cap
reintroduces the VM-reap gap it was meant to close and lands as a false
"refused" on a slow bot.

**`LAND_LOCK_STALL_BEATS`/`LAND_LOCK_HANG_BEATS` are not the exception, and the
difference is worth reading before "repairing" them out** (CLOUD-499). They are
counts of beats **since the last advance**, and the count RESETS on every
advance — a phase transition, a check-run turning, a poll going round. So they
bound nothing about how long a legitimate landing may take: one that keeps
producing state changes never reaches either, however slow it is. What they bound
is how long we keep believing a holder that has stopped producing evidence, which
is what the rolling TTL above already does one signal shallower. The TTL notices a
holder that stopped **beating**; these notice one that stopped **landing** — the
case liveness cannot see, where the lease renews forever and `status` reports a
healthy hold. A deadline on the whole wait would still be the banned thing.

`land`'s closing `could not delete origin/<branch>` is **expected output, not a
failure.** GitHub's auto-delete-on-merge wins the race, so the branch is already
absent by the time `land` asks. Observed on four consecutive lands, each merged
with the branch gone (`git ls-remote` confirms). There is nothing to repair here
— a `land` that deleted successfully would be the one doing redundant work.

## The lease

`land-lock` is a compare-and-swap on `refs/heads/batten-land-lock` — one
operation, no service, no API. Four things the design was pressure-tested into,
each of which cost an incident:

- **It is a BRANCH — and this premise is UNTESTED and probably a misdiagnosis.**
  The claim was: the agent proxy 403s a push outside `refs/heads`, and GitHub does
  not enforce the fast-forward rule off `refs/heads` either. **No test anywhere
  asserts either half**; the code only _defaults_ unqualified names to
  `refs/heads/` (`lease.rs:2845`), which is a naming convenience. `git ls-remote
origin` shows `refs/notes` DOES exist on this remote. And `mem:github-access`
  measures the real mechanism: **proxied, `git` authenticates with the INJECTED
  token, which 403s any write it is not scoped for** — same symptom, different
  cause, and the same root cause as CLOUD-1569. CLOUD-416 (Urgent, never started)
  records that this misdiagnosis cost **the lease being implemented four times**,
  and CLOUD-416 itself repeats the wrong cause, so its write probe must run
  fenced and PAT-authenticated or it will re-measure the credential bug and bake
  it in as an environment fact. Treat the namespace question as open; see
  `mem:decision/landing-architecture`.
- **Renewal is `--force-with-lease=<ref>:<observed>`**, a true CAS. `PATCH` with
  `force:false` does not give one. Create stays a plain push, so acquire is an
  atomic test-and-set.
- **The body carries a nonce.** Git addresses by content, so two mints agreeing
  on holder and expiry produce the same sha, and pushing a sha the ref already
  holds is an "up to date" no-op reporting success — a rejected claim reading as
  a win.
- **Rolling TTL (120s) with a 30s heartbeat**, not a static `p95 x 3`. A static
  TTL must bound how long a hold might legitimately take, which is a guess wrong
  in both directions; a rolling one bounds only how long until we notice a holder
  stopped beating. Three missed beats is the Raft/etcd margin.

Enforced at three points, deliberately: `ready-guard` (free, local, a receipt),
`ci-lease-precondition` (server-side, costs a cancelled matrix), and `land`
itself. The first is a fail-fast convenience — a hook can be unloaded — so the
CI-side check is the load-bearing half. Every one of them **fails open**: a gate
that cannot look must never become a gate that blocks everything, because the
cost of failing open is one matrix and the cost of failing closed is the fleet.

## Why there is no clock, anywhere

`ci-wait` is unbounded by design and `tests/land.bats` asserts the task carries
no wall-clock timeout. The tests are held to the same bar, and the shape to copy
when a case genuinely needs a precondition the runner might not create is
CLOUD-448's, in `tests/land-lock.bats`: **retry the SETUP, never the
MEASUREMENT** (retrying the measurement is drive-to-green), and `skip` with a
diagnostic naming the ticket when N attempts fail to establish it.

The failure this prevents is subtler than a flake: a guessed `sleep` standing in
for "the background thing has happened" makes a case pass **vacuously** on a
loaded box — the process is alive because it never ran, so a regression is
invisible on exactly the runs where the suite is slowest.

## The host's background time limit

`land` has no clock of its own (above). The **host** does, and it bounds every
backgrounded call. All of the following was measured on 2026-10-15 in Claude Code
2.1.301 (CLOUD-2365, CLOUD-2366, CLOUD-2368), and each can be reproduced with
the command given:

- **The limit and where it came from.** 2.1.285 (29 Sep 2026) added it.
  2.1.288 limited it to unattended sessions (`-p`, Agent SDK, CI, cloud). Before
  that, background commands ran unbounded.
- **The formula.** `grep -aoE 'function hPe\(.{0,260}' /opt/claude-code/bin/claude`:
  - the default is `BASH_DEFAULT_TIMEOUT_MS`, or 120000 when unset;
  - `hPe` is `BASH_MAX_TIMEOUT_MS` raised to at least that default, or 600000
    raised the same way when unset;
  - the background ceiling is `min(max(7200000, hPe), 2147483647)`, about
    24.8 days at most;
  - a call that names no `timeout` gets `max(1800000, BASH_DEFAULT_TIMEOUT_MS)`;
  - a value that doesn't parse as a positive integer counts as unset.

  `background_max` in `hook.rs` mirrors this, and `timer pin missing` pins its
  answer. The environment owner sets `BASH_MAX_TIMEOUT_MS`, in the environment's
  variables. This environment uses 604800000 (one week).

- **The two stop reasons.** `grep -aoE 'kie=\{[^}]*\}' /opt/claude-code/bin/claude`:
  - `deadline` reads "stopped after reaching its background time limit". Relaunch.
  - `memory_pressure` reads "stopped because the system is running low on
    memory". The host's notice says **"Do not start it again on your own"**. It
    fires only while the session is idle under critical memory pressure.
- **The tool cgroup.** `cat /proc/self/cgroup` shows
  `memory:/process_api/<uuid>/claude-code-bash` for every Bash command, even with
  `CLAUDE_CODE_TOOL_MEMORY_LIMIT` unset. Its `memory.limit_in_bytes` is 14343688192. Each command runs as its own session and process-group leader.
- **A stop walks the process TREE.** It doesn't stop a process group or a
  cgroup. Measured with a backgrounded script under `timeout: 60000` that started
  four children:
  - the leader and its direct child died;
  - three children reparented to pid 1 all survived: a plain `&` child (still in
    the leader's process group), a `setsid -f` child and a double fork;
  - all three survivors stayed in `claude-code-bash`.

  So a child orphaned before the stop outlives it, and only `land`'s own reap of
  abandoned groups clears it (`BATTEN_TASK_PROGRAM_ROOT`, CLOUD-2366; `[task] program_root` once the pinned release carries it, CLOUD-2370). The reap
  signals a group only when `reapable` holds (`lib.rs`): a member began before
  the registrant's last stamp (`collect::group_orphaned` — a pgid number stays
  reserved while any member lives, so a reused group's members all began later),
  neither its leader nor its registrant is still a member, and the group is not
  the reaper's own. A leader test alone cannot decide
  this: a reused group loses its leader as easily as an orphan does.

- **A container restart is a reboot.** Measured 2026-10-16: `btime` changed,
  every process died (a detached ticker included), and the disk survived,
  uncommitted edits too. Nothing survives a restart, which is the crash-only
  case: the next run's entry is the recovery (CLOUD-2373).

- **What keeps the VM awake.** A harness-tracked background command keeps the
  session live: #1128's backgrounded `land` lived about two hours, until the
  limit stopped it (CLOUD-2132). A `nohup`'d process alone is not tracked work.
  A reclaim ends everything, which is why crash-only stays the design.

## Verdicts

- One roster, `CI_REQUIRED_CHECKS` in `mise.toml [env]`, read by `checks-green`
  and by `land`'s `graded_runs`. Two copies drifted once and that was CLOUD-327.
- **Each name is judged by its LATEST run** — a sha accumulates a check-run per
  event, and a draft-created head carries its `opened` skip set forever.
- **A head the lap never REBASES has only that skip set, and the lap stopping
  there is the loop working.** Measured 2026-09-19 on #995: trunk had not moved,
  so nothing was replayed, no push, no fresh sha — only the draft `opened` skips.
  `land` refused to read them as an answer, exited 3 naming the remedy, re-drafted
  the head and cancelled the matrix it would not use, sparing the fan-in carrier
  (`land.rs`: `the_run_carrying_the_fan_in_is_spared_and_the_rest_are_not`,
  `a_red_head_is_redrafted_and_a_green_one_is_left_ready`). The next lap re-readied
  and `ready_for_review` minted the replacement set, which is what those `types:`
  entries exist for (CLOUD-503). Nothing here needs repairing, and three separate
  diagnoses in one session said otherwise before checking — `gh pr create --draft`
  is AGENTS.md step 1, not the cause; the cancellations are designed, not a race.
  When this shape appears, read `land`'s own test names before filing anything.
- `skipped` and `cancelled` are **not** bad conclusions; they are the absence of
  an answer, and reading either as red wedges a branch with no exit. `absent` is
  different again and is tolerated only where a workflow is path-filtered.
- **That rule has a live hole: `CI_FANIN_CHECK` holds ONE name and this repo has
  TWO fan-ins** (`final` and `action-final`), so the superseded-run handling never
  applies to the second (CLOUD-1663, open). A cancelled `action-final` writes a
  real `failure` — its `if: always()` fails the `needs:` assertion — and that
  conclusion is an ANSWER, so it outranks the later run's non-answer and is read
  as red. Measured twice: PR #848 `38fd230c`, PR #946 `0f943701`. **A failed
  conclusion is permanent on its sha**, so re-lapping cannot clear it — an
  unchanged sha creates no new run and the next lap re-reads the same failure for
  a full `verify`'s cost. Only a NEW sha clears it, which is free when `main` has
  moved and unavailable when it has not. Only branches touching `test.yml`'s
  `paths:` (`action.yml`, that workflow, `crates/batten/tests/fixtures/repos/**`)
  ever see it, so it reads as intermittent while being deterministic.
- Exit **3** is "no answer yet" and is a first-class outcome, not a failure to
  decide. Exit **2** is "could not look", and it must never be reachable from a
  path that would otherwise spend a matrix.
- The fast-forward verdict is keyed to the PR's own comment id via the
  workflow's `run-name`, because an `issue_comment` run attaches to the
  default-branch tip and carries nothing else that identifies the PR. Reading it
  by timestamp alone means reading strangers' refusals as your own.

## A verdict covers the bytes it read, and nothing later

The repeated own-goal on this loop is not a gate being wrong; it is a green
verdict being quoted over a tree that moved after it was taken. Measured five
times in one session (2026-08-25), same shape each time:

- `lint:clippy` run, then test cases appended — `verify` found `doc_markdown` in
  the appended lines;
- `lint:clippy` backgrounded, then `rules.rs` edited while it ran;
- `test:bats` torn by a full disk, its partial output read as a pass;
- a `hook` behaviour tested against an installed binary built before the fix;
- `git checkout -- <file>` after a mutation run, which restored the COMMITTED
  file and silently discarded an uncommitted repair — twice.

The cost is a wasted `land` lap each time, which is a CI run plus a rebase.

Two habits close it, and neither is "be careful":

- **Re-run the check after the last edit, not before.** A step receipt keys on
  input content precisely so a re-run over an unchanged tree is nearly free
  (CLOUD-424) — so the second run costs almost nothing and is the only one whose
  verdict covers what you are about to push.
- **Never restore a mutated file with `git checkout --` while an uncommitted
  change is in it.** Commit first, or write the original back from a copy taken
  before the mutation. A mutation sweep that restores from the index destroys
  exactly the work being verified.

`verify` catches all of it, which is the design working. It catches it one lap
later than a local re-run would, and the lap is the price.

## A union is the wrong resolution when one side REMOVED

The recurring conflict on this loop is `mise.toml`'s `MUTANT_GATES`: one very long
comma-separated line both sides append to, so nearly every lap that conflicts
conflicts here. The obvious resolution is a union of the two lists, and it is
correct **only while both sides added**.

Main also _removes_ entries, and a removal is a decision. `8b619266` dropped
`release-trigger-independent` because `mutate sweep` answered `no-suite` — the
gate's mutation cannot be driven, so the row became a coverage claim with nothing
behind it and moved to `#MUTANT-EXEMPT`. A mechanical union silently resurrects
exactly that, re-reddening `mutate census` with a name main had just retired, and
nothing in the conflict markers says so.

**Resolve to main's CURRENT list plus this branch's own additions** — diff your
side against `origin/main`, not against the merge base, so a deliberate removal on
main survives the resolution. Check the resulting count: main's N plus your
additions, with no duplicates and nothing you did not intend to re-add. Measured
2026-09-12 on #946, caught only because the entry's name looked unfamiliar.

The neighbouring trap is the opposite direction: `$MUTANT_GATES` entries are
**module names resolved against files on disk** (`mutate::sources_for` →
`policy/{name}.rego`), never rule ids. Renaming them to follow a rule-id rename
stands the census's subjects up against names no file carries — main keeps
`leased-push` while that rule's id is `branch write unsafe`.

## The gates that refuse a repair

| Gate              | Refuses                                                                                        | Bypass                           |
| ----------------- | ---------------------------------------------------------------------------------------------- | -------------------------------- |
| `ci-local-parity` | a `pull_request` job with no lease precondition; a precondition body run without `\|\| exit 0` | — (gate, not a hook)             |
| `ready-guard`     | `gh pr ready` without verify + linear-check receipts for this exact HEAD, or without the lease | `BATTEN_READY_GUARD_BYPASS=1`    |
| `run-shape-guard` | discarding a verdict-bearing command's exit status                                             | `BATTEN_RUN_SHAPE_BYPASS=1`      |
| `contract-drift`  | nothing — it reports, once, that the surface moved under a running session                     | `BATTEN_CONTRACT_DRIFT_BYPASS=1` |

## Backing out a speculative lap loses an unpushed amend, and the reflog's answer is a trap

When another branch holds the lease, `land` **speculatively linearizes** onto that
branch's unlanded commits — "the main that is about to exist" — and says so. A
`verify` failure on such a tree may not be yours, and `land`'s own refusal names
both remedies: rebase `--onto origin/main <borrowed>`, or, since nothing borrowed
has been pushed, `git reset --hard origin/<your-branch>`.

**TAKE THE FIRST.** The second is refused outright whenever the replay rewrote
the borrowed commits — which on a speculative lap is always: the rewritten copies
exist in no other clone, so `history-drop` reads the reset as discarding work and
stops it. Measured 2026-09-19, and the class's own override did not open it: a
`history drop unpushed` admission was requested, answered and spent TWICE — once
against the commit sha, once against the subject its refusal line prints — and
the reset was refused unchanged after each. Fixed by CLOUD-1826: paste the
pointers the refusal prints (`1 <sha>`), not the sha alone. The rebase
went through on the first try.

Take the second anyway, on the rare tree where the guard lets it, and two things
happen that the message does not mention. Measured 2026-08-28.

**The reset goes to the last PUSHED state, so an unpushed amend is gone.** A
message corrected between the last push and the speculative lap — declaring a
`!`, adding a `BREAKING CHANGE:` footer, anything `semver` or `commit-lint` asked
for — is not on the branch afterwards. Nothing warns, because the tree is
identical; only the commit object differs.

**The reflog offers it back, and taking that offer is worse than redoing it.**
The amended commit is still reachable and `git log` shows it intact. But if the
amend happened _during_ the speculative lap, it was made on the borrowed base:
its parent and its tree are both different from the pushed commit's. Resetting to
it silently reintroduces the other branch's unlanded commits into your branch —
the exact thing the reset was undoing. **Check `git rev-parse <a>^ <b>^` and
`<a>^{tree} <b>^{tree}` before trusting a reflog entry to be "the same commit
with a better message."** Same tree and same parent means it is; anything else
means it is a different change wearing the same subject.

The cheap answer is to redo the amend on the clean pushed commit. It costs one
gate run and cannot borrow anything.

## Porting a lifecycle: four owner decisions, each a pointer

Recovered from PR #848's session (2026-09-06), where a port carried every STEP
of `land.sh` and dropped its LIFECYCLE with every gate green. Each rule lives
on its row; this section is the pointer, not the argument.

- **Crash-only is the architecture** (CLOUD-1558). The lock and the reaper
  exist because the container crashes and leaves zombies. Recovery is the NEXT
  instance's job on entry — reap, then reclaim, then register — and `Drop`,
  `trap` and in-process unwinding are never the mechanism.
- **Read the retired program line by line** (CLOUD-1559). Every line is a
  measured decision; each gets `carried`/`changed`/`withdrawn`/`lost`. The
  losses cluster in trap handlers and top-of-file guards, which no test title
  covers. The audit's remainder is CLOUD-1561.
- **No gate but a commit-message gate distinguishes committed from dirty**
  (CLOUD-1565). `verify` runs over a dirty tree with a content-keyed receipt;
  `tree-clean` gates the push only. Commit early, push to the draft, rewrite
  draft history freely; the Stop arm is CLOUD-1503's `commit-or-discard`.
- **One PR, unless a merge is a precondition of correctness** (CLOUD-1566).
  A second PR is justified only by a two-merge dependency, claimed in the Ready
  block's `blockers`. Priority, reviewability, "land the fast part first" and a
  one-off sequencing instruction given for a single race never qualify: each
  extra PR is a whole CI matrix and a whole lap. This line used to read "an
  efficiency, not a commandment", and that hatch is what let a plan split one
  bundle into two PRs against AGENTS.md's "one PR all of it" (2026-09-25).
- **The wait is working time** (2026-09-26). While `land` holds the tree —
  a 20-40 min `verify`, then CI — prepare the next change in a separate
  worktree (`git worktree add ../<name> -b <branch> origin/main`): read the
  code, draft the edit, run its unit tests there. The tree coming back should
  mean committing, not starting to read. An agent that idles through a lap
  pays the lap twice. **The worktree shares the main checkout's `target/`**
  (`CARGO_TARGET_DIR=<main>/target`), and `land` runs from the main checkout
  only: two warm targets exceed this box's disk floor, which is how a worktree
  `land` failed on 2026-09-26.
- **A slow local check gets CHEAPER; it never moves to CI** (2026-09-26). CI
  confirms, it never discovers (AGENTS.md, "Workflow contract"), so "make
  `verify` faster by running X only in CI" is not an option to weigh or to
  offer as an override ask — it is a change to the principle, and a principle
  change is never framed as an override. `fb9d8d99`'s approximated musl lane is
  not a precedent: it kept a local approximation. The remedy for a slow gate is
  its own cost (`perf-gate`: one profile for both arms, a content-keyed base —
  CLOUD-1891).

The composition itself is a declared list with a durable compensation per step
(CLOUD-1556 carries the Pkl default and its schema; CLOUD-1564 `Push`'s row),
and the sleep policy that the raced wait needs is CLOUD-1557.

## The write gate, and the two stores that decide when it opens

`turn mint ahead` (`batten.toml:1411`) denies every mediated **write** while the
`unlanded-nudged` marker is set, until a GREEN `verify` receipt exists **for the
current HEAD** (`checks = ["verify"]`, `key = "head"`). No override route and no
`bypass_env`, deliberately. Two things follow that cost a session each.

**Record the branch plan TERMINAL before running `verify`.** `plan cover partial`
/ `plan declare held` (`batten.toml:6218`) is **tree-scoped**: any `pending` or
`in_progress` entry in `.git/batten-receipts/plan.<branch>` reds every
`batten-check`, therefore every `verify`, therefore writes no receipt, therefore
shuts the write gate. `deleted` is the withdrawal token the gate itself names
(`policy/plan-complete.rego:76-81` splits terminal from in-flight), and
`batten record plan` stays reachable while the write gate holds — it is a verb,
not a mediated write. `printf 'CLOUD-1234 deleted' | batten record plan` is the
free exit; escalating this to a human as an override request is reading the
refusal instead of the rule.

**A red `verify` at HEAD with the marker set is a genuine deadlock, and the exit
is to move HEAD, not to route around the gate.** Measured 2026-09-18: a landed
`clippy` denial needed a one-line source edit, the edit was a write, and the write
needed a green receipt the edit was the only way to earn. Running `verify` again
does not open it — a red run writes nothing. What works, and what does not
launder the gate: **push first** (so nothing is lost), then `git reset --soft` to
the last commit that HAS a green `verify.<sha>` receipt under
`$GIT_DIR/batten-receipts/`. The tree keeps every change, HEAD is a head the gate
already accepts, and the fix lands in that window. A `--force-with-lease` push
afterwards must name the sha it replaces (`=<ref>:<sha>`); `branch write unsafe`
refuses the bare form, because a bare lease compares against a tracking ref a
`fetch` just moved.

**A protected-path override binds the RULE the refusal line ends with, not its
verdict.** `path write refused .github/workflows/ci.yml Edit protected-mutation`
is admitted by `override request --rule protected-mutation --verdict "path write
refused" --subject <path>`; `--rule "path write refused"` issues and spends
cleanly and the write is still refused, because nothing reads that binding
(measured 2026-09-26). Rule and verdict may legitimately share a name, so the
request cannot refuse the mismatch — read the last field.

Amending or letting `land` rebase invalidates the receipt the same way — so do
the whole edit inside one green window and commit last, rather than committing
into a window you then have to re-earn.

**`refusal::first_sighting` keys its store under `$GIT_DIR`**, not the state root
(`refusal.rs:367`, `STORE = "batten-sightings"` at `:402`, fail-open → `true`). A
repeat renders SHORT — `hook::deny_text` returns early at `hook.rs:4832` and drops
the `— <gloss>` clause with every remedy. For a TEST this is the trap: a fixture
with no `.git` of its own resolves the **enclosing repository's** store, so a
"cold state root" controls nothing and two fixtures share one sighting history.
Give the fixture its own repository. A tree-wide `GIT_CEILING_DIRECTORIES` is the
wrong instrument and reds `acceptance_corpus`, whose fixtures legitimately inherit
the enclosing repo. And a case asserting two refusals render ALIKE passes
vacuously when both are short: assert the first-sighting rendering (the `—`) too,
or the mutant survives.

## A control must control the thing the code actually reads

Three wrong diagnoses in one session, each reported before any was reproduced,
one of them filed as an Urgent row that then had to be rewritten with a
correction: concurrency over `/tmp`; a shared state root; a fixture-builder
mismatch. The real cause was the `$GIT_DIR` store above — which none of the three
controls touched. The reproduction that "confirmed" a divergence reused one
fixture repository, so runs 2–4 were repeats **by construction** and the varying
output was the short rendering, not the variable under test.

Before filing, reproduce with the suspected variable held fixed by a mechanism you
have **read in the source**, not assumed from its name. If the control does not
provably reach the value the code reads, the run measured nothing.

## Measured 2026-10-02 (#1084, #1086), each now a gate rather than advice

- **`land` replays a merge-carrying branch by merging trunk in** (CLOUD-2054).
  It used to refuse, and squashing to get past that refusal cost the `!` marker,
  per-commit changelog granularity and history. Never squash to dodge a refusal:
  repair the gate.
- **`land`'s push replaces only a remote value this clone has seen** (CLOUD-2056).
  That means the sha it last pushed, an ancestor of the pre-replay head (recorded
  as `rebase replayed <head> <from>`), or an ancestor of HEAD. Any other value
  sends nothing and reads as `push raced`.
- **Every git call batten allows is pre-approved** (CLOUD-2057, the `git` preset).
  So the push that lifts `turn mint ahead` is plain
  `git push --force-with-lease=<branch>:<sha-you-replace>`, and the host no longer
  re-decides it. A destructive call, or a push naming the trunk, stays the host's
  to ask about. `tests/it/git_preset.rs` refuses any refusal whose git route is
  itself refused or ungranted.
- **`perf-pair` compares two DIFFERENT binaries or says it could not look**
  (CLOUD-2060). Both arms share one `batten` unit identity in the shared target
  dir, so the second build read as fresh and "head" was the base, byte for byte.
  Every such lap had passed vacuously. An arm switch now runs
  `cargo clean -p batten` first.
- **The `bats` required check is the `test:cargo` job under its old name**
  (`ci.yml`'s `bats:` job runs `mise run test:cargo`). Dropping it from
  `CI_REQUIRED_CHECKS` stops requiring the test suite. Renaming it is a two-step
  roster change.
- **The `fast-forward` bot reads TRUNK's `CI_REQUIRED_CHECKS`**, not the head's. A
  roster change lands before the job it describes goes away.
- **`step run` hides a failing step's output.** Rerun the underlying command:
  `cargo nextest run --workspace --no-fail-fast` for `test:cargo`, and
  `batten semver check` for `semver`.
- **A new preset needs the FULL suite before `land`.** `policy_presets`
  (`PRESET_SCOPES`) and `scratch_names` caught registration gaps that every
  targeted tier passed. `semver` catches a changed `pub` signature, which needs
  `!` and a `BREAKING CHANGE:` footer.
- **Test stubs and truncation are portable by gate** (CLOUD-2055).
  `stub_portability.rs` holds every `#!` literal to the `shell * unsafe` rows, and
  `truncate_handle.rs` holds every `set_len` to an inline `.write(true)` handle.
  A clippy `disallowed-methods` ban is the wrong shape here: its per-site waiver
  is what `waiver add refused` forbids.
- **A `#MUTANT` script may not contain `|`.** `mutate` splits a row on every pipe.
  Anchor patterns `^…$` to the code line, because `cargo fmt` re-indents, and an
  unanchored pattern then matches only its own declaration and "survives" while
  testing nothing.

## Measured 2026-10-20 (CLOUD-2376)

- **An uncommitted `batten.toml` source pin burns every lap, and the stop does not
  name the pin.** Working a draft against the branch's own engine means flipping
  `engine = { release = "vX" }` to `{ source = "<digest>" }`. Leaving that flip
  UNCOMMITTED is the trap: `verify` runs `linear-check`, which ends in
  `batten receipt record linear-check`, which refuses because "the working tree
  differs from HEAD in 1 path(s), so a receipt keyed to that commit would attest
  bytes no commit contains". `linear-check` fails, `verify` fails, and the lap
  dies at `check run red` naming the HEAD — not the pin. Two laps were spent this
  way before the gate log was read. **The pin is for building and testing, not for
  landing: restore it with `git checkout batten.toml` before the first lap.**
  Committing it instead is worse — a non-release pin must never reach `main`.
- **A completion notification is not the log, and `batten task alive` is the only
  truth about what is running.** A backgrounded `mise run land` that has not
  notified may be mid-`verify` for many minutes; the tail of its output file still
  shows the last lap line and reads exactly like a finished run that said nothing.
  Before starting a second loop, ask `mise run alive` — `alive: nothing registered`
  is the answer that licenses a new one. Two concurrent landing loops were started
  from a tail that looked idle.
- **Never reach past `mise run land` to its inner verb.** The lifecycle tasks are
  run as written, never wrapped in bespoke retry or pre-check logic, and
  `cargo run -p batten -- land lap` typed by hand is that wrapping with the loop's
  own bookkeeping removed. `main` advancing under the branch is the loop working.
  It is also refused: `cargo run loose` (`batten.toml:925`) denies a bare `cargo`
  on the mediated surface with `require_via = "mise"`, so the task's own inner
  call is allowed and yours is not. See `mem:toolchain-and-hooks`.

## Measured 2026-10-07 (CLOUD-2090)

- **The harness subscribes every PR it creates to PR events. Never unsubscribe.**
  `unsubscribe_pr_activity` requires approval, so calling it stops the whole
  session on a step with no part in the work. This happened twice in one session.
  Leave the subscription in place and ignore its events. Act only on a real CI or
  review finding. A CodeRabbit rate-limit notice, or a third-party suite finishing
  on a draft, needs nothing. `land` is what drives the PR.
- **A reclaim can leave a stale `target/release/batten` ahead of the release.**
  mise puts `target/release` ahead of `~/.local/bin` on `PATH`, so hk's hooks run
  that build. When the pin moves, the commit hooks refuse with
  `pins vX and this engine is vY` even though `batten --version` in the shell
  reports the pin. Delete the stale binary and the download is used. Never
  rebuild a release you can download.
- **A `mise.toml` task with arguments runs from a single-string `run`, with any
  `get_env(...)` in `env`.** The shell census reads parentheses and quotes as
  shell. So an inline template call makes the task count as shell, and
  `shell_banned::this_repositorys_own_tree_passes` refuses the rise.

## Rollout posture

Every mechanism here fails open on a clone that predates it, so none of them
binds an agent that never fetches. `branch-age-check` is the backstop: a branch
old enough to be dangerous is already failing a gate for being old.
