---
batten:
  governs:
    types: [rego]
---

# Authoring a policy module

These load when you write or edit a `.rego` module — `policy/*.rego` in this
repository, or a vendored preset under `crates/batten/src/policy/presets/**`.

**Two kinds of statement live here and they are not interchangeable.** The
**shape** rules and the `[[pattern]]` rule are refused at **load time** rather
than at adjudication, which is the point: a module that breaks one fails to load
and says why, instead of loading and deciding nothing. Everything after them —
which `input.*` keys exist, module-or-preset, the two test tiers, choosing a
mutation that discriminates — is authoring judgement with a partial mechanism
behind it at best, and the preset exemption is a named gap rather than a rule.
Each section says which it is; §"What this file does not gate" is the summary. An
opening that claimed load-time refusal for all of it was the defect this file
exists to warn about, one level up, and review of #694 is what caught it.

## Landing the edit: your first write to a registered module is refused, and that is expected

**A registered module is a protected path by DERIVATION** — from the `[[rule]]`
table, not from a glob (CLOUD-1226). `protected` in `batten.toml` lists three
entries and `policy/**` is not among them, so reading that list and concluding
the tree is open is the first half of the trap; the second is meeting
`path write refused` / `protected-mutation` on your first `Edit` and concluding
it is closed. Neither is true. The `policy/**` tree **is a live surface: 294
commits touch it.**

**The discriminator is one question: does the class's redirect name another
WRITE ROUTE, or a PROCESS?**

| class                  | its redirect names                               | so the write is   |
| ---------------------- | ------------------------------------------------ | ----------------- |
| `.serena/memories/**`  | `write_memory` / `edit_memory` / `rename_memory` | through that tool |
| `policy/**`            | "change it in a pull request"                    | **the admission** |
| `batten.toml`          | "change it in a pull request"                    | **the admission** |
| `.github/workflows/**` | "change it in a pull request"                    | **the admission** |

Only the first names a tool that performs the write. The other three name how the
change must be **reviewed** — nothing edits rego for you — so writing the path
directly is the only route left, which is the override's own precondition
verbatim. A redirect naming a process is an instruction about the diff, never a
prohibition on the author.

The route, and it leaves a record rather than a hole:

```
batten override request --rule protected-mutation \
  --verdict "path write refused" --subject policy/<module>.rego
# answers on stdin, one line each, `<id>=<text>`:
#   precondition=…   the class's precondition and the fact satisfying it here
#   lost=…           what is lost if you do not override
#   rejected-route=… which declared route you rejected, and why it does not apply
# then ONE yes/no to the owner through the host's question tool, naming
# `protected-mutation policy/<module>.rego`, with an `Admit…` option
batten override spend --admission <address> --rule protected-mutation \
  --verdict "path write refused" --subject policy/<module>.rego
```

**The owner opens it, never the agent (CLOUD-2926).** `protected-mutation` is an
owner-only route: `spend` admits only when `.batten/asked.jsonl` holds the
owner's answer, recorded by the question hook after the admission was issued,
naming the same rule, verdict and path, and selecting an affirming option. Your
stdin answers are the recorded reasoning; they never authorize. Without the
owner's answer `spend` exits 3 and the admission stays issued, so it spends once
the owner says yes.

`spend` prints an `Admits-*` block that goes in the commit message. It is
**self-verifying**: the address is computed over the binding _and the answers_,
so editing the reasoning afterwards breaks the pairing and no store access is
needed to notice. The gate never adjudicates the reason — presence and
well-formedness only, which is non-negotiable rule 3 — so the answers are for the
reviewer, and writing a thin one costs you nothing at the gate and everything at
review. `batten step run policy-test` is the named checker for a module edit; run it
before the commit, not after the push.

Precedent, so this reads as ordinary rather than exceptional: `6f998b01`
(`policy/harness-wiring.rego`), `a3f98d8e` (`batten.toml`), and CLOUD-1451, which
prices repairing a `#MUTANT` comment at one admission per module and treats that
as a cost to reduce rather than a wall.

**THE FAILURE THIS SECTION EXISTS TO STOP IS A PUNT, and it has happened twice.**
`6f998b01`'s own body retracts the first — _"That PR's body claimed the fix was
'unfixable from a session … no bypass key'; that was wrong … the route is the
admission below."_ The second (2026-09-24, CLOUD-1907) met the refusal on a
one-comment fix in `skill-frontmatter-complete.rego`, called the refusal correct,
filed the fix as a new row instead of doing it, and published the claim that an
agent cannot edit a registered module in four places — one of them a commit
message now immutable on `main`. Both sessions had the route available and read a
remedy string as a closed door. **A refusal whose declared route you decline to
take is a decision you owe an answer for, not a wall.**

## The shape

Three rule names are fixed, under the `data.batten` prefix, with the sub-package
the consumer's:

| name                    | what it is                                                |
| ----------------------- | --------------------------------------------------------- |
| `data.batten.rules`     | the predicate ids this module declares — a `contains` set |
| `data.batten.violation` | the findings, each carrying the `rule` id it belongs to   |
| `data.batten.deny`      | the composed set the engine reads                         |

Those three names are the query root, so a module publishing `denies` instead of
`deny` contributes nothing and fails nothing. `rules-drift` holds the names above
to `policy.rs`'s own constants.

**Deny-first, structurally — a module can never allow what anything refuses.**
That is what preserves house-style §8's raise-only invariant: a module adds
refusals, so enabling a bundle cannot weaken policy and the contradiction class
is removed by construction rather than by review.

**The one other output is `data.batten.preapprove`** (CLOUD-1949): a set of ids
from this module's own `rules`, saying the host need not ask the operator. It is
not an allow. `compose` in `lib.rs` reads it only on `PreToolUse` and only after
the engine's whole answer — every typed row and every module's deny — came back
`Allow`, so it can turn a prompt into a grant and never a refusal into anything.
An id outside `rules` is could-not-look, like a violation's. The measured reason:
a session halted on host prompts for the very `batten` verbs the gates prescribe,
and a raise-only engine had no way to say "this call is already decided".

**A predicate id is a string literal INSIDE its `violation` rule**, never derived
from the rule's name. `policy test`'s coverage binds on that literal, because a
`test_<id>` naming convention would be satisfied by a test that never touches the
predicate.

## A refusal is `{rule, verdict, subjects}` — there is no `msg`

Refused at **load**, in both directions, so this belongs with the shape rules
above rather than with the authoring judgement below.

```rego
violation contains {
	"rule": "shell-rule-retired",
	"verdict": "shell edit refused",
	"subjects": [{"path": path}],
} if { ... }
```

`verdict` is a **token** the `[[verdict]]` registry declares; the prose that used
to live in `msg` lives there, once, where a gate can read it. A module binding
`msg` fails to load and says which key; so does one raising a token no row
declares, one raising a token declared as a tombstone, and one that **composes**
its verdict with `sprintf` — a class a reader cannot look up is not a class. The
other direction is refused too: a `[[verdict]]` row nothing raises fails the load,
because a class no gate reaches reads as coverage while its routes have never been
walked.

The measured reason (CLOUD-1050): `msg` was a `String`, so a refusal naming no
remedy, naming a task that does not exist, or offering an override with no
precondition were all _expressible and none checkable_. Two of those were live in
this repository when the row was written.

`subjects` is optional and ordered, and every member is a **tagged pointer** —
`{path}`, `{path, line}`, `{count}`, `{artifact}` — never prose, which is what
makes non-negotiable rule 4 structural here rather than a habit each module keeps.
The **first path-bearing subject becomes the finding's own pointer**, so the order
is a statement about which one a reader should follow first; a class with nothing
to point at omits the key rather than inventing one. The bare-string `deny`
channel carries a token too, and is held to the same registry.

`"counted": true` is the one other key: every blocking firing is then journaled by
rule and subject for `batten doctor gaps` (CLOUD-2292). The rule asks, so the engine
never names a class it counts; a non-boolean value is could-not-look.

## Patterns come from `[[pattern]]`, never inline

An inline regex is **refused at load**. A pattern is a `[[pattern]]` row read as
`data.batten.patterns["<id>"]`, so one concept has one spelling and duplication
becomes unwritable rather than merely detectable.

The measured reason: one concept was spelled 19 different ways across 17 shell
programs before the registry existed. A convention would not have stopped that; a
load-time refusal does.

**NEVER BUILD A PREDICATE ON TEXT A ROUND TRIP REWRITES, and never spell a
threshold as a pattern.** Two failures, one root: reaching for the registry
because it is the nearest declaration surface rather than because the thing being
declared is a concept with one spelling.

A tracker sanitises what it stores. This consumer already declares
`ready-issue-mention-markup` **because** a bare issue key comes back wrapped in
`<issue …>` markup — so a rule matching key text is matching the one thing the
round trip is known to mangle, and it will pass in a fixture and fail in
production. Measured 2026-09-01: a prose-dialect ratchet was drafted as
`^CLOUD-([0-9]{1,3}|1[0-3][0-9]{2})$`, a key range in alternation. Wrong twice —
arithmetic is not a concept, so a range is unreadable and unmovable in a regex,
and the decision turned on rewritten text. It is a **value** now, in `[ready]`.

Its replacement carried a subtler form of the same error and is worth the
sentence: a key ORDINAL — trailing digits, no separator assumed — reaches no
consumer literal and passes `no-tracker-key-in-core`, yet still requires keys
that are numeric AND monotonic with creation order. Three popular trackers give
that and a slug- or UUID-keyed one does not, where it would resolve to nothing
and **fail silently**. Prefer a fact every tracker actually stamps: the row's
creation instant, compared as fixed-width ISO-8601, which is what
`filed-here.rego`'s `predates_the_branch` already does.

**A PRESET IS EXEMPT, AND IN A PRESET YOU WRITE THE LITERAL INLINE.** This
paragraph told authors the opposite — that the exemption was "a hole rather than
a design" and to "write the row" anyway — and following it produces a **dead
gate**, which is strictly worse than the duplication the registry exists to stop.

A `[[pattern]]` row is CONSUMER config. A preset is compiled in and reaches a
consumer who wrote no rows, so `data.batten.patterns["x"]` resolves to undefined
there, Rego reads undefined as _does not hold_, and the rule decides nothing while
loading clean. `policy.rs` states it at the exemption's own site: the demand is
"unsatisfiable… a consumer cannot add a `[[pattern]]` row on its behalf, and the
preset cannot read one." CLOUD-934 predicted the failure in those words before it
happened; CLOUD-1161's `ci-hygiene` preset is it happening, two predicates dead.

Rule 1 still binds the literal, and that is what makes inline safe here rather
than merely necessary: a preset ships everywhere, so its pattern could not name a
consumer even if you wanted it to.

**The load-time tier cannot see this** — `policy test` reported 330 passed over
the dead version. `crates/batten/tests/it/policy_presets.rs` is what catches it,
because it runs a preset's suite the way a consumer gets it. Give your own
compiled tier the same empty vocabulary (`patterns: &[]`) for the same reason: a
harness that declares the ids is supplying input no consumer supplies, and its
deny cases then pass for the wrong reason.

Whether presets should get a vendored inventory of their own is CLOUD-934's open
question. Until it lands, inline is the answer and not a compromise.

## Which `input.*` keys exist, per surface

**The two surfaces are different shapes, and a key from the wrong one is a silent
dead gate.** Rego reads an undefined path as undefined, so the body never holds,
so the `violation` set is empty — and a dead gate and a clean tree are
byte-identical on the decision surface. That is not hypothetical: a module copied
from `policy.rs`'s own doc iterated a tree key the engine never built, passed its
own suite green, and enforced nothing.

**The class is not ours, which is the reason to expect it rather than to guard
against it once.** Surveying registry tooling for CLOUD-1107 reproduced it in the
field, in the most mature instrument in that space: run without `--v2`, OpenTelemetry's
`weaver` evaluated a Rego policy over a knowingly-broken registry and printed
`✔ No 'after_resolution' policy violation`, **exit 0** — because the module reads
`input.registry.attributes`, a key the v1 schema never builds. Same shape, same
silence, same green. A policy engine plus a schema that can disagree about which keys
exist produces this defect by construction, so the second tier below is the only thing
that distinguishes a passing gate from an absent one.

A **tree**-scoped module (`scope = "tree"`, run by `batten check`) reads
`input.tree.documents`, `input.tree.lines`, `input.tree.invocations`,
`input.tree.uses`, `input.tree.units` (per-unit syntax counts off the one lossless
parse — CLOUD-1008), `input.tree.base` (the same `units` and `uses` read at a row's
declared `base`), `input.tree.coupling` (M-score, Decoupling Level, propagation cost
and largest cycle over the `uses` graph, head and base — CLOUD-2821),
`input.tree.tracked`, `input.tree.traversals`, `input.tree.missing`,
`input.tree.produced`, `input.tree.records`, `input.tree["records-blocked"]`,
`input.tree.landing`, `input.tree.shell` (the shell detector's answer over the
declared `[census.shell]` homes, both sides of the delta — CLOUD-2625), and the git
family —
`input.tree.git-head`, `input.tree.git-refs`, `input.tree.git-ranges`,
`input.tree.git-remote`, `input.tree.git-status`, `input.tree.git-worktrees`,
and the repository-state three CLOUD-843 added — `input.tree["git-tags"]`,
`input.tree["git-config"]`, `input.tree["git-index"]`.

**The repository-state three each key by the declaration as written, and each
keeps an ANSWER apart from could-not-look one level down** (CLOUD-843). A tag
glob (`tags = [...]`, matched as `git tag --list` matches) that selects nothing
is an empty list, and unlike `git-history` the family does NOT null on a shallow
clone, because a listing walks no history. A config key (`git_config = [...]`)
that no scope sets has a `null` `effective` and an empty `scopes` map; each value
carries git's own `boolean` reading, so a module never re-implements
`--type=bool`. A pathspec (`index = [...]`, git's rules without magic) carries
`entries`, `diverged` and `untracked`, and a clean spec is three answers, not
`null`. `commit-meta` was widened in the same row — `subject`, `authored`,
`committed`, `signed` (header presence, never validity) and `paths` — and still
has no body field.

**`git-worktrees` is the one whose EMPTY value is an answer, so it is worth the
sentence the rest of the family does not need** (CLOUD-1424). Everywhere else here
an empty collection is the could-not-look shape one level down — an unresolvable
ref is absent from `git-refs`, a range that would not read is absent from
`git-ranges`. Here the main checkout keeps no registration at all, so `linked: []`
is a repository that genuinely has no linked worktrees, `null` is the registry
that could not be read, and a predicate collapsing the two reports clean over a
checkout it never looked at. Each entry is `{id, present, locked}` and carries no
path: a linked worktree may live anywhere on the machine, so its base is read to
decide `present` and dropped at the boundary — rule 4 held in the fact's TYPE, the
same way `commit-meta` has no body field.

**`base-delta`'s `patch-id` is the one member of that fact NOT computed the way
its siblings are, so it is worth the sentence they do not need** (CLOUD-1484). The
three path lists are a tip diff over the WORKING TREE; this is a merge-base diff
over COMMITTED bytes. The two therefore disagree on a stale branch and on a dirty
one, deliberately: a module asking which files this branch touched wants the
lists, and one asking whether a change was ATTESTED wants the identity, because an
attestation must not move when somebody saves a file and must not be restated by a
rebase — `land` rebases every lap, and a per-lap re-attestation is the cost that
gets a gate switched off. Its `null` is could-not-look AND the empty diff: a branch
that changed nothing has no identity, `cumulative_patch_id` refuses to mint one so
two empty changes cannot compare equal, and a predicate reading that absence as
_unattested_ refuses a checkout with nothing to review. Do not re-derive an
identity from the path lists — that is a second notion of _the same change_, free
to disagree with `landing`'s about exactly the rebase the key turns on.

**`records-blocked` is the recorder surface's could-not-look, and its EMPTY value
is an answer** (CLOUD-1126). `records` already distinguishes a record that could
not be read (absent from the map) from one that was read and is short; neither
says that a row's SELECTOR matched a call which then failed to produce what the
row reads. That third arm is the one nothing downstream can re-derive, because
the call is gone by the time a gate reads the store — measured where
`pr-body-closes` selects a `gh pr view` on a host with no `gh`, so `filed-here`'s
closes-the-row exemption was unreachable rather than unsatisfied. The store is
written only when a row is blocked, so its absence and its emptiness are one
fact: read a PRESENT entry, and never infer one from an absence.

**Twelve of those keys are DECLARED READS whose subject is not the working tree**,
and grouping them is worth a sentence because each answers a question no walk
can: `input.tree["base-delta"]` is how the declared globs' paths differ from a
declared base rev — `added`, `edited`, `deleted`, `code-changed` and the base side
of every EDITED path's lines, which is what lets a module decide a CHANGE rather
than a state (CLOUD-1059), plus `patch-id`, the identity of the whole change;
`input.tree.symbols` is where a delegated analyser
resolved a named type, by NAME rather than by spelling, and carries the
`provenance` of the tool that produced it — the first `Cost::Effect` fact
(CLOUD-760); `input.tree.external` is a file outside the repository root, resolved
against a launcher root the row names (CLOUD-1167); `input.tree.staged` is a
path's INDEX bytes, which `tracked` explicitly is not (CLOUD-1203);
`input.tree["git-history"]` resolves a declared PATTERN rather than a named ref,
so a tag glob answers where `git-refs` cannot (CLOUD-1200);
`input.tree["commit-meta"]` is a range's identity fields and carries no message
body (CLOUD-1187); `input.tree.state` is the engine's own finding store per
declared ref (CLOUD-1203); `input.tree.forge` is the forge's verdict for a
declared SHA, from a record a producer wrote outside the engine (CLOUD-1154);
`input.tree["tool-verdict"]` is a third-party tool's verdict keyed to
(tool, pinned version, input digest), so a differently-pinned or stale record
does not answer (CLOUD-1171); `input.tree.minted` is one declared FIELD of a
receipt the MEDIATED boundary already wrote, bounded by how old the reading is —
which is what makes it a different family from `captured`, whose store is keyed
by content, carries no clock, and would answer a question about a mutable field
from whichever read sorts first in digest order (CLOUD-1310); `input.tree.plan` is the adopted gate
runner's EFFECTIVE plan for a declared surface, acquired from the runner rather
than re-derived from its config — `Cost::Effect`, in `symbols`' class, and bound
to an `inputFingerprint` over HEAD and every differing path's CURRENT bytes,
because dirty and index state move a selection without moving HEAD (CLOUD-949);
and
`input.tree.captured` is a declared REDUCTION
over the capture store — `present`, `count` or a bounded token, never a payload
(CLOUD-1188); and `input.tree.review` is whether a VENDORED agent prompt was
dispatched over a declared subject, keyed by (prompt digest, subject digest) so
editing the subject leaves the record under a name nothing looks up (CLOUD-472).

**`review` is the one key whose ARM a module must get right rather than merely
its spelling, so it is worth the extra sentence.** A declared id ABSENT from the
map was never dispatched, and that absence is the ONLY thing a predicate over it
may refuse on. Its `findings` are pointers — `{path, line, clause}`, with no
field an agent's prose could occupy — and a module refusing on what the agent
CONCLUDED would be a gated-model verdict wearing an exit code, which non-negotiable
rule 3 forbids. `forge-verdict-required` refuses the opposite arm for a reason
that does not carry: the forge is a third party that may legitimately not have
judged yet, where a review this branch was supposed to dispatch and did not is
the branch's own conduct.

**THERE IS NO INSTANT KEY, AND THAT IS A DECISION RATHER THAN A GAP**
(CLOUD-1170). A module never sees a timestamp to compare, so do not go looking for
one: what reaches a decision is an already-resolved verdict — `receipt::Validity`
is `Valid` / `Expired` / `Missing`, which is fresh, expired and could-not-look.

The reason is the same one `waiver.rs` states for a waiver's expiry and
`rules.rs`'s `max_age` states for a receipt's age: **the clock is the boundary's,
never the decision's.** A row declares the bound, the boundary compares where the
record is already being read, and the core is handed the answer. `hook --instant`
supplies the instant that comparison uses, so the same instant over the same tree
yields the same verdict — which a clock READ can never do, and which §6's
byte-stable output requires.

Projecting the raw integer instead would cost two things worth naming. Every
module would compare in its own spelling, which is a second authority over time —
the disagreement class this file already records for parsers. And byte-stability
would break by construction, because a value that differs per invocation makes one
tree produce different bytes. If some later predicate genuinely needs arithmetic
over an arbitrary timestamp, that is its own row with its own argument to make.

A **mediated-call** module (`scope = "mediated_call"`, run by `batten hook`)
reads `input.call.command`, `input.call.segments`, `input.call.programs`,
`input.call.event`, `input.call.operation`, `input.call.tool`,
`input.call.arguments`, `input.call.writes`, `input.call["lap-held"]` (each of
the call's writes that lands in a live `land` lap's checkout, as `{path}` or
`{git}`, `null` while no lap is live — CLOUD-2832), `input.call["commit-stamp"]`
(per commit-creating git program, its directory, `denied_half`, `unresolved`
and `signer_refused`, with the call's overrides applied; always an array, empty
where nothing was judged — CLOUD-2976, CLOUD-2999), `input.call["commit-unplaced"]`
(`true` where the call commits in a directory that cannot be placed — CLOUD-2999),
`input.call["run-in-background"]`, `input.call["background-max"]` (the host's
background ceiling in milliseconds, `null` where the host reports none —
CLOUD-2365), `input.call["final-message"]`,
`input.call.transcript`, `input.call.forge` (a forge event's tokens — event,
action, repo, number, sha, ref and key — `null` on every host event,
CLOUD-2689), `input.call["stop-repeat"]` and
`input.call["permission-mode"]` (the host's mode, `null` when it sent none —
CLOUD-1949), `input.call.cwd` (the call's canonical start directory),
`input.call.roots` (the sorted canonical roots of every directory the call acts
on, `[]` when none is in a repository and `null` when one cannot be placed) and
`input.call.home` (the session's canonical home, `null` where it has none) —
CLOUD-2672, `input.call.host` (`disposable` where `BATTEN_ENVIRONMENT` declares
the container so, `machine` otherwise — CLOUD-2709), plus the `facts` object.

**A segment's `construct` is the one field that is about the command's SHAPE
rather than its text** (CLOUD-1381), and it is worth its own sentence because it
exists to replace a habit. `null` at the top level; inside a control-flow node it
is `{kind, role}` — `kind` one of `until`, `while`, `if`, `for`, `select`,
`case`, `function`, and `role` either `condition` or `body`. Compare it as
`segment.construct.kind == "until"`, never by hunting for the word: `run-shape`
established "this call waits on a condition" by finding the literal `until` in
some segment's `words`, which worked only because the boundary used to split on
`;` and had no idea what a loop was. A parse has no such token — the keyword IS
the node — so a predicate written that way now matches nothing and refuses
nothing. Reading the node is also tighter: `for` is excluded because it is a
different `kind` rather than because a word list omits it, and a `!` before the
test lives inside the condition instead of needing to be filtered out.

**The `facts` object is where the hook-surface FACTS live, and it is not
`input.call`.** That distinction is the one this file's own reader gets wrong
first: `input.call.*` is the envelope — what the harness handed over — and
`input.facts.*` is what the boundary RESOLVED about it. Measured while landing
CLOUD-856, where a module that reached for its fact under the `call` object
instead of `facts` evaluated, read undefined, and refused nothing, with its own
suite green throughout. Spelled that way deliberately: `rules-drift` holds every
backticked, fully-qualified key in this file to the generated schema, so naming
the wrong one even as a warning is itself the defect — a reader copies it, and
the gate is right to refuse.
`input.facts["dispatch-cleared"]` is a boolean for a session-management call
whose prompt carries both dispatch receipts (CLOUD-1978), `null` when the
receipt store could not be located.
`input.facts["dispatch-row"]` is `{key, state}` for a session-management call
whose message names its row on a `row:` line — `state` one of `unread`,
`unready`, `ungroomed`, `stale` or `ready`, read from the `issue-read` and
`groom` receipts — and `null` for any other call (CLOUD-2965).
`input.facts["dispatch-revision"]` is `{known, pushed}` for a `create_session`
call carrying a `source_revision`: whether that commit is in this clone and
whether a remote-tracking ref reaches it, read with no network call; `null` for
any other call, and when this clone could not answer, which a module refuses on
(CLOUD-3021).
`input.facts["owner-quote"]` is `{markers, unfound}` for a `send_message`,
`create_session`, `save_comment` or `save_issue` call: the count of quoted owner
answers in its judged text and of those no asked-ledger entry holds, never a
byte of the text; `null` for any other call (CLOUD-2968).
`input.facts["row-rulings"]` is `{recorded, kept, patch}` for a `save_issue`
naming its row by key in `id` whose `issue-read` receipt records an owner-ruling
marker: the count of recorded markers, how many of them the call's
`description` still carries (all of them when it carries none), and whether the
call is a partial `patch`; counts and a boolean, never a byte of the body, and
`null` for any other call (CLOUD-2966).
`input.facts["red-head"]` is the current branch's red-head record a red landing
stop wrote — each failed run with whether its log was read, and each check still
running — or `null` when the branch has none (CLOUD-2270).
`input.facts["install-pending"]` is the session setup task's `{state, task,
pid, pending, dispatch, dispatching}`: its state from the task registry
(`undispatched` where `SessionStart` prepared setup and the agent has not
dispatched it yet, with `pid` null), the call's command-position programs that
resolve to nothing, under the environment manager's install root, or are the
manager itself, empty once the task said `ok`, the one dispatch command, and
whether this call is that dispatch; `null` where no setup was prepared
(CLOUD-2840).
`input.facts["session-parent"]` is `{parent}`: `true` when this session's own
parent record names a parent session, `false` when it names none; `null` with
no record or no session id on the call (CLOUD-3000).
`input.facts["shell-introduced"]` is `{look, reason}` for a write: whether it
authors shell (`is`, `is-not`, `could-not-look`) and, when `is`, by `shell-path`
or `shebang` — decided in Rust by `shell.rs`, never the content (CLOUD-2335).
`input.facts["pinned-programs"]` is the landed example; `input.facts.tasks` is
the task runner's own argv, read from a receipt minted at session start so the
mediated path parses no manifest (CLOUD-856); and `input.facts.extracted` is a
declared extractor's COUNT over this session's transcript — an integer over
typed events, never a byte of the session (CLOUD-1172).

**TEXT NEVER CROSSES INTO A MODULE; THE ENGINE MAY READ IT** (CLOUD-1254,
CLOUD-1921). `transcript.rs`'s header states that every event is built from a
TYPED field — a call's `name`, a result's `is_error` boolean, a hook's
`exitCode` — and that _"the free-text payload is never interpreted and never
emitted"_, because a transcript is the richest source of secrets the engine can
be pointed at. That is a rule about what a MODULE receives, and it holds: no
span of session text, no score, no vector reaches `input.*`.

It is not a rule that the engine never reads text. `record decide turn-writes`
already applies `[[pattern]] finding-citation` to assistant prose in
`crates/batten-base/src/turn.rs` and keeps only a boolean. That shape — the engine
reads, reduces to a typed fact, the module decides over the fact — is the
admissible one, and a Batten-managed classifier is the same shape with a better
reducer: pinned by digest, deterministic, its text kept in the engine, only a
label from a closed set reaching the module (CLOUD-1921). Rule 3 forbids the
GATED model's judgement, never a model Batten runs (house-style, principle 3;
`mem:doctrine/model-verdict`).

So `extracted` may grow an arm whose result is typed — a count of stranded turns,
a label — however its reducer reads. What it may never grow is an arm whose
RESULT carries the text.

`programs` is the ARGV ALREADY READ (CLOUD-1028), and it is NOT `segments` under
another name: one entry per segment, each carrying the EFFECTIVE program, the
`arguments` that program was handed, and whether a mediator selected it.
`segments[_].words[0]` is the first word as written; `programs[_].program` is
what will actually run once the boundary has looked through wrappers,
environment assignments, every spelling of the mediator's own invocation, and —
since CLOUD-1382 — the shell grammar that can stand where a program is written.
Reach for it rather than deriving one from the other: a module re-deriving that
is a second authority over an argv reading the engine already owns, and the six
constructs the table below measures are what the derivation misses.

**`arguments` is the half that makes the anchor usable, and its absence was a
trap rather than an inconvenience.** The list is `filter_map`ed — a segment with
no program at all yields no entry — so `programs` and `segments` do not share an
index, and a module anchoring on the program had nothing to correlate its own
flags ON. Every one that tried joined back by value (`program.program ==
segment.words[0]`), which is the same first-word anchor wearing a second
reading, and it stops agreeing the moment the two readings differ. Read
`arguments` instead.

`input.call["run-in-background"]` is a property of the CALL rather than of the
command (CLOUD-1094), and it is three-valued: `true`, `false`, or `null` where
the host said nothing. Compare it with `== true`, never for truthiness — most
hosts send no such key, so reading absent as `false` is a claim about all of
them. It is `Field::RunInBackground`'s answer rather than a raw key, so a module
never has to know whether its host spells it `run_in_background` or
`runInBackground`.

**Anchor a program on `programs`, never on `command` and never on a segment's
first WORD.** This passage has been wrong twice in the same direction, and both
corrections are kept because the second one is what the first taught.

`input.call.command` is the line exactly as written, so
`split(input.call.command, " ")[0] == "git"` asks about the first word of the
whole LINE — and a real agent command is compound most of the time. Measured on
the vendored preset that spelled it that way: `git push --force origin main`
denied while `cd /tmp && git push --force origin main` was allowed, with a green
suite over it (CLOUD-857).

**The remedy this file then taught was `segment.words[0] == "git"`, and it is one
construct short of the program** (CLOUD-1382). `words[0]` is the first WORD, and
six shell constructs occupy that position in their own right. Measured over the
compiled binary, adjudication only, one preset:

| command                                          | exit |
| ------------------------------------------------ | ---- |
| `git push --force origin main`                   | 2    |
| `(git push --force origin main)`                 | 0    |
| `time git push --force origin main`              | 0    |
| `! git push --force origin main`                 | 0    |
| `{ git push --force origin main; }`              | 0    |
| `command git push --force origin main`           | 0    |
| `if true; then git push --force origin main; fi` | 0    |

Every one runs the force push, and every one is one keystroke. The reason the
table is here rather than only on the row is that ~80 modules were about to copy
whatever this paragraph said.

`input.call.programs` is the argv the engine already read — the effective
program per segment, resolved through environment assignments, wrapper programs
and the shell grammar above — with `name` for the program reached through a
path, `arguments` for what THAT program was handed, and `mediated` for whether
the pin selected it. For `git`, `gh` and `mise` it also carries `subcommand`,
the first bare word past the program's own value-taking options, and
`global-options`, the words before it verbatim (CLOUD-2354); both are `null` for
a program with no declared option table. So the correct predicate is still
short, and it correlates:

```rego
some program in input.call.programs
program.name == "git"
program.subcommand == "push"
```

Never `"push" in program.arguments`: membership fires on `git commit -m push`.
And never parse the global options in Rego: the engine's table is the one copy,
and a module that needs to judge them reads `global-options`.

**`programs` is RECURSIVE, and `batten` and `cargo` have tables too** (step 14).
A program that runs other programs is followed into them by the engine, once,
for every module: a shell's `-c` script, `eval`'s words, `exec`, the binary
`cargo run` starts (named by `-p`/`--bin`, else the workspace's one binary),
the argv after `--` in `batten step run`, `find -exec`, `watch` and `env -S`.
Each inner entry carries `via` (`script`, `cargo run`, `step run`, `ci step`,
`exec`; `null` where the call wrote it), `unread` (`true` where its text would not parse and was read by
whitespace, so an unparseable script is not a bypass) and `receipted` (`true`
for everything a `batten step run` reaches, the binary a `cargo run` inside it
starts included, since the run writes that step's receipt). `batten`'s verb is its
`subcommand` and the verb after it is `nested` (`batten land lap` is
`land`/`lap`), and a `mise` entry's `tasks` is every task it starts by any run
spelling. `input.call["task-programs"]` follows those tasks into their bodies
from the task receipt (`null` where it could not be read), so a module classifies
a `mise run` by what it reaches rather than by a list of task names.
`input.call["step-programs"]` is every program a task body runs under `step
run` (`null` where the receipt could not be read): the land stages, derived from
the manifest, so a stage gate names no step. Never
re-derive any of these in Rego: `policy/land-stage-direct.rego` reads them and
parses nothing.

Reach for `arguments` rather than the segment's words whenever a flag has to be
the program's own: a `git status` beside an `hg push --force` is two facts, and
reading the whole segment merges them into a refusal nobody can act on.

`input.call.segments` is still `hook::segments` projected — the same quote-aware
tokenizer `shape` and `pipeline` rows are decided by — one entry per list
element, each carrying `words`, `redirects` (the redirection tokens, which are
the suffix of `words` — CLOUD-2670), `raw`, the `terminator` that followed it
(`"&&"`, `";"`, `"||"`, `"|"`, `"&"`, or `null` where the command ended), and
`input-redirect`. A program's `arguments` exclude its redirections: they are
what it was handed, and a redirection is never handed to the program. Read it
for the SPAN's own structure, which is what those
fields are: what the element's status is handed to, whether it binds stdin, what
was literally written. A program is not one of them.

**The engine half of CLOUD-1382 is a declared STOPGAP and that row stays open.**
`hook.rs`'s `SHELL_GRAMMAR` is a list, a list cannot enumerate a grammar, and
`effective_program`'s own posture — _"Known wrappers only; anything
unrecognised keeps the fail-open posture"_ — says how the next token stays
silent. The fix is a parsed command line, which is CLOUD-1381.

**`input-redirect` is per SEGMENT and that is the whole of it** (CLOUD-613):
whether THIS element binds stdin, by `<`, `<<` or `<<<`, outside a quoted span.
A heredoc binds to the element that writes it, so
`git commit -F - && mise run land <<'EOF'` gives `land` the message and git
`/dev/null` — and the command STRING carries an opener either way, which is why
no predicate over `command` can tell that from `git commit -F - <<'EOF'`.
Compare it with `== false`, never as `not segment["input-redirect"]`: Rego reads
an absent key as undefined and `not undefined` HOLDS, so the negated spelling
denies everything on an engine that stopped emitting the field, where the
comparison allows — the direction a miss is supposed to fail in.

**That is a rule about the DIRECTION, and copying the spelling onto a conjunct
that EXEMPTS inverts it** (CLOUD-1521). `x != true` and `x == false` are both
undefined on an absent key, so the body does not hold; `not x == true` holds.
Inside a refusal that means `== false` is right, as above. Inside an exemption it
silently exempts everything — measured on `policy/task-substitution.rego`, whose
`entry.mediated != true` permits every substitution on a build that stops
emitting the field. Ask which way an absent key must resolve to REFUSE, then pick
the spelling; and write a case that OMITS the key, because a suite where every
fixture spells it cannot see this at all.

Segments arrive with heredoc **bodies already dropped**, which is the same
change read forwards. A body is data, not shell, so a `;` in a commit message no
longer splits the list and a `nohup` in a documentation paragraph is no longer an
invocation (CLOUD-723, measured twice in one session on the commands that were
documenting the rule). A module therefore does **not** scrub for heredocs, and a
new one copying `run-shape.rego`'s hand-rolled `openers`/`body` comprehensions is
copying the era before this projection.

A **newline is whitespace, not a separator** — bash disagrees, and the bound is
deliberate rather than an oversight: promoting it would change every landed
`pipeline` verdict. So the shell following a heredoc's terminator joins the
segment its opener was written in, and a two-command call written across lines is
judged as one segment.

**AND "it under-denies, which is the sanctioned direction" IS MEASURED
BACKWARDS** (CLOUD-1287). That sentence stood here and was false of the arm that
matters most: one segment means `effective_program` resolves the FIRST line's
program for every operand on every line, so a declared `protected_readers` entry
was unreachable from any script. Measured over the shipped binary, one protected
path, the same read twice: `stat -c %s batten.toml` allowed, and the identical
`stat` written on line two after `cd /tmp` REFUSED, naming `cd`. That is an
OVER-deny, on a read, which is the direction that gets a guard switched off
rather than the sanctioned one.

The bound above still holds for segment identity — `terminator` is unmoved and no
landed `pipeline` verdict changed. What changed is narrower and lives in the
engine rather than in a module: a segment carries `lines`, one `SegmentLine` per
constituent command, and `hook::per_line` is the one reading of it. Every walk
that resolves a PROGRAM reads that; the walks that ask about the SPAN — what a
terminator hands the status to, where a stage sits among the others — keep
reading the segment. So a module reading `input.call.segments` sees exactly what
it saw before, and must not grow its own line splitting to compensate — that
would be the second authority two sections up already refuses.

**THE HELPER THIS PARAGRAPH USED TO NAME IS GONE, and both halves of what it said
about it were narrower than the truth** (CLOUD-1381). It described
`hook::line_bounded_words`, which split a segment's own `raw` at newlines and
re-entered `segments` per line, and said "only the mutation walk and the
unknown-program walk read it". A parser does not need to re-split anything — the
constituent commands are nodes, so `lines` is derived rather than recovered — and
the reading is now every mediated walk rather than two: the shape rows, the
receipt rows, both pipeline scans and the substitution scan were all resolving the
FIRST line's program, which is a bypass on four surfaces and a silently undemanded
precondition on the fifth.

A `SegmentLine` carries its own `raw` as well as its words, and that half is what
makes a row's `contains` decidable per line. Matching it against the whole segment
lets line one's text qualify line two's program — `echo origin/main` then
`git rebase --continue` satisfies a row keyed on `origin/main` and refuses the
second line for a string it never contained, which is an over-deny and so the
direction that gets a guard switched off.

**AND SINCE CLOUD-1381 THAT ONE PARSER IS A PARSER**, which the paragraph below
was written before and is worth stating because it changes what the rule buys.
`hook::segments` was a character walk — one `chars.next()` loop deciding quoting,
escapes, heredoc bodies, here-strings and whether an `&` belonged to a
redirection, all at one position in one pass. It could not fail, so a command it
mis-split produced a confident wrong shape that no gate could tell from a correct
one, and CLOUD-857 is that measured. It is `rable` now, a GNU Bash 5.3-compatible
recursive-descent parse, and two things follow that a module may rely on.

`input.call.segments` is `null` where the command **would not parse**. Rego reads
that as undefined and therefore as _does not hold_, so a predicate over segments
cannot fire on a call nobody could read — the same abstention shape as
`input.tree.missing`, one surface over. Do not read an absent segment list as a
clean command.

And a command inside `$(…)`, `<(…)`, a subshell or a compound body **is a
segment** (CLOUD-1257, which the walk could not reach at all). So a predicate
counting segments, or asserting something about every one of them, now sees
commands it did not see before; that is the gate working rather than a
regression, and a module written against the walk's blindness is the thing to
re-read.

The parser delimits words and does **not** remove quotes — `hook::unquote` does,
as a leaf operation over a token whose extent is already settled. That boundary
is stated here because it is the one place a reader will expect more than
arrived.

**AND A PARSE IS NECESSARY WITHOUT BEING SUFFICIENT — the residue is named here
so the next author finds it rather than discovering it** (CLOUD-1381's own
acceptance). A correct tree gives STRUCTURE; it does not make a command whose
text is not known until it runs decidable. `eval "$CMD"`, `bash -c "$VAR"`,
`sh -c "$(build_it)"` and anything assembled at runtime all parse cleanly, and
what they parse to is a two-word command whose second word is an expansion. The
program that will actually run is not in the tree, because it is not in the
string.

**Those read as an ordinary allowed command today, NOT as could-not-look, and
that gap is the honest statement of where this row got to.** `Look::CouldNotLook`
is reserved for a command the parser could not read at all; a command it read
perfectly and whose MEANING is deferred to runtime is a different thing, and
collapsing them would make every `eval` in a task body unanalysable. Closing it
is a predicate — a module refusing an interpreter flag whose operand is not a
literal — and a predicate is a row of its own, not a property of the parser.
What the parse buys is that such a rule is now WRITABLE: `segments` carries the
program and its operands as structure, so "an `eval` whose argument contains an
expansion" is a question a module can ask. Before, it was not.

There is **one parser**, and a module must not grow a second: no `split` of the
command line, in Rego or in Rust. **The reason is not effort, and giving it as
effort was this file's own defect** (CLOUD-1104): the cost was stated as ~60
lines of hand-rolled string work forced by builtins this build supposedly lacks,
which sent every author toward exactly the duplication the `[[pattern]]`
registry two sections up exists to make unwritable — and `Cargo.toml`'s feature
list is the one authority on what regorus carries, never a sentence here.

The real reason is that **a second parser is a second AUTHORITY, and the two can
disagree.** `hook::segments` is what `shape` and `pipeline` rows are already
decided by, so a module reading the same call through its own tokenizer can deny
a command the engine allows, or allow one the engine denies, over a quoting or
terminator case neither author had in mind. CLOUD-857 is that disagreement
measured rather than imagined — `git push --force origin main` denied while
`cd /tmp && git push --force origin main` was allowed, with a green suite over
it — and CLOUD-843's wave 1 copies this template ~80 times, so the second
authority would arrive ~80 times with it. `batten policy test` **fails** a
mediated-call module whose every `test_` rule passes a bare command, so a suite
blind to this class cannot ship green.

The last three are the **Stop** projections (CLOUD-1051) and every one is `null`
on every other event, which is the three-valued read working rather than a gap: a
module asking for them at `pre-tool` gets undefined, Rego reads undefined as
_does not hold_, and a Stop predicate therefore cannot fire on a tool call. They
are `call` fields rather than facts because nothing resolves them — the harness
hands them over. `transcript` is the **path**, never a byte of the session; a
module wanting the contents asks for a fact the engine resolves.

`schema/policy-input.schema.json` and `schema/policy-call.schema.json` are the
authority and are generated — do not hand-edit either, and do not restate the key
set anywhere else. `rules-drift` holds the lists above to those two files, **as a
set equality in both directions** — so a key named here that the engine cannot
emit is a finding rather than a trap for the next author, and a key the engine
DOES emit that this file does not name is a finding too.

**The second direction was claimed here before it was held, which is the reason
it is now spelled out** (CLOUD-1206). This paragraph said the lists were held and
only the first direction was checked; measured 2026-08-30, the schema declared
`base-delta` and `symbols` and this file named neither — `base-delta` being the
projection a Todo row was about to re-derive a diff for. A false assurance is
worse than an unclaimed gap, and the sentence above is the anchor
`schema-key-undocumented` keys on: it fires over the file that makes this claim
and is silent over every file that does not, which is what keeps it from
demanding that 25 keys be enumerated everywhere.

**`input.tree.missing` is the could-not-look channel, not a fact.** A declared
source that will not parse belongs there rather than being silently absent, and a
module that iterates only `documents` reports green over a file it never read.
Write the `missing` clause.

**AND IT FIRES — since CLOUD-1049, which this file has now been wrong about in
both directions.** It first carried a parenthetical saying the engine half did
not populate; that was replaced by a claim the row had shipped when it had not;
that was replaced by a measured table saying the channel was dead. The channel is
live now, and the reason the history is worth keeping is that every one of those
revisions was written confidently and two of them were false.

**What the defect was, because it decides where you look if it recurs.** The
projection was never the problem — `tree_document` built a correct
`input.tree.missing` all along. `policy_rule` then discarded the whole document
one line later whenever anything failed to acquire, so the clause could not fire
and neither could any OTHER predicate in the same module, including one whose
body is `true`. A gate switched off by the state of one of its own inputs, at
exit 0. One guard, downstream of every push into the channel.

**Confirm a channel with an UNCONDITIONAL arm, never with an arm over the channel
itself.** A probe whose only clause reads `missing` cannot tell an empty channel
from a module that never ran, and that is precisely why two measurements on
CLOUD-1049 missed the larger half and reported it as an unfilled channel. Add a
`violation` with body `true` and see whether it speaks.

**The two causes stay distinct and a module may rely on that**: a path that never
entered the acquisition set is `Absent`, one that was read and would not parse is
`Unparsed`, and `NotAcquired` keeps them apart deliberately so a policy cannot
mistake "could not parse" for "not there".
`crates/batten/tests/it/rules_drift.rs` carries one case per cause, reaching one
class by two routes, which is what proves the distinction survives projection.

**A module that carries no `missing` clause still abstains.** The engine reports
`RuleSkipped` for it rather than a clean tree, so CLOUD-251's "never an empty
deny set" is intact — but abstention is not a finding and nobody reads it.
Write the clause; it is the difference between the engine recording that it could
not look and your gate saying so.

Assert it in the second tier, in-process over the engine function that builds
the input, never with `with input
as` — that fabricates the very shape the engine may be unable to produce, which
is how the dead clause survived this long.

## A graph builtin RAISES on a null graph, so guard it before the call

`graph.reachable`, `graph.reachable_paths` and `walk` are available since
CLOUD-1863 — regorus's `graph` feature, which names no package. They are the only
way to ask a TRANSITIVE question, because Rego forbids a self-referential rule
and a hand-expanded closure silently under-reports past its own bound.

**They do not abstain the way every other undefined read does, and that is the
whole of what a module author must know.** Measured 2026-09-19: a seed naming a
node absent from the graph yields an empty set, silently; a 200-node cycle
terminates in 243us; and a **`null` graph raises an evaluation error** —
`` `graph.reachable` expects object argument. Got `null` instead ``.

That last arm is the trap. `input.tree.*` is `null` exactly when the engine could
not look, so the natural spelling — hand the fact straight to the builtin — faults
on precisely the input the three-valued model exists to express. And CLOUD-1049
measured what a fault costs: `policy_rule` discards the whole document, so every
OTHER predicate in the same module stops deciding too, silently, at exit 0. One
unresolvable source switches off a module that has nothing to do with it.

So bind the graph behind a type guard and let the rule be undefined, which Rego
reads as _does not hold_:

```rego
task_graph := {name: depends_of(name) |
	some name, _ in input.tree.documents["mise.toml"].tasks
} if {
	is_object(input.tree.documents["mise.toml"].tasks)
}
```

The could-not-look case then belongs where every other one does — a `missing`
clause — rather than inside the builtin call. `ci-cache-declared` is the landed
instance of both halves.

## Module or preset

**An in-repo module by default.** A preset only when the predicate stays generic
once the consumer's facts are pulled out into `batten.toml`.

Forcing a consumer-specific gate into a preset is how non-negotiable rule 1 gets
violated by a well-meaning migration — and it makes fidelity unanswerable, because
a split deliberately sheds content, so "identical behaviour" is the wrong test for
the preset half alone.

## Two test tiers, and the second is not optional

The module's own `test_` rules are the **load-time** tier. They pin the predicate.

The second tier proves the ENGINE builds the input the predicate reads. It is a
`crates/batten/tests/*.rs` case that calls, **in-process**, the engine function
that BUILDS that input over a fixture tree, and asserts the keys the predicate
reads are filled. A `with input as` case cannot do this: it fabricates the very
shape the engine may be unable to produce, so it passes over a key nothing fills
and over a channel nothing populates. Both live instances of that class were
found by adding the second tier, not by reading. **The tier never spawns the
compiled binary**: the binary adds argv and process plumbing, which is not this
tier's subject, and it costs the case its 10 ms budget (`.config/nextest.toml`).
A spawn is held to `binary_spawn_ratchet` (CLOUD-2904).

`batten step run policy-test` runs the first tier for every registered module and enabled
preset.

**WHY A REGO MODULE CARRIES ROWS AT ALL: cargo-mutants is the mutation
harness, and it mutates Rust only.** A `.rego` module (like the YAML and TOML
sweep routes) is a source cargo-mutants cannot reach, so it declares its own
mutations as `#MUTANT` rows that `batten mutate sweep` applies. That is the row
mechanism's whole remit: the non-Rust fallback, never a second harness for Rust
(`rules/rust.md`). **A module in `$MUTANT_GATES` DECLARES the suite its mutations must
redden** — `#MUTANT-SUITE crates/batten/tests/<x>.rs`, beside its `#MUTANT` rows —
and a declared mutation whose named case does not exist is reported rather than
silently counted.

**That is CLOUD-1267's change, and the sentence here used to say the opposite.**
It read _"a gate that remains registered also needs `tests/<gate>.bats` to exist,
because `mutant` resolves a gate's suite by that name"_ — which was true, and was
the reason 32 of 32 modules carried a `#MUTANT-EXEMPT`: the runner hardcoded a
path no module may have, `V-SHELL-RULE-ADDED` refuses adding one, and 141
compiled-binary tiers were therefore unreachable. `batten mutate` resolves the
DECLARED path instead, so a `.rego` module names the tier that actually drives
the engine and the exemption is withdrawn rather than renewed. A new module's
second tier is still `crates/batten/tests/*.rs` and never a `.bats`.

**Naming a tier is not the same as being covered by it, and the sweep is what
tells them apart.** A tier that drives the FACT a predicate reads — the
`*_facts.rs` family — never installs the module, so no case in it can turn red
under a mutation of the predicate: the row is declared, it SURVIVES, and the
survivor is the finding. `#MUTANT-OWNER <KEY>|<why>` names the row that owes the
missing tier and **changes no exit code**; a declaration that suppressed the
finding would be the laundering the runner exists to refuse.

**Choose a mutation that discriminates.** A mutation over a conjunct that some
other conjunct already excludes will survive, and surviving is the only way you
find out. That happened here: a declared mutation on `privileged-lane`'s third
conjunct survived because the input it named was excluded by the first.

## What this file does not gate

`rules-drift` holds the key lists above to the generated schemas **in both
directions since CLOUD-1206**, and nothing here holds anything else. Currency is
now bought and it is still not compliance: the gate cannot catch an author who
does not read this file, and a §7 claiming otherwise would be the defect
`rules/scanning.md` already records for its own case. The previous
revision said this bought "currency, not compliance" while only one direction was
checked, so it was overstating the first half and understating nothing — which is
the shape worth remembering, because a paragraph disclaiming the ambitious
guarantee reads as honest while the modest one it does claim is unheld.
