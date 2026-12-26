---
batten:
  governs:
    types: [rego]
---

# Policy inputs: which `input.*` keys exist, per surface

**A key from the wrong surface is a silent dead gate.** Rego reads an undefined
path as undefined, the body never holds, and a dead gate and a clean tree are
byte-identical. `schema/policy-input.schema.json` and
`schema/policy-call.schema.json` are the authority, generated; never hand-edit
them. `rules-drift` holds the lists above to those two files, as a set equality
in both directions, so a key named here the engine cannot emit, or one it emits
that is not named here, is a finding.

**Tree surface** (`scope = "tree"`, `batten check`): `input.tree.documents`,
`input.tree.lines`, `input.tree.invocations`, `input.tree.uses`,
`input.tree.units`, `input.tree.base` (units and uses at the row's `base`),
`input.tree.coupling` (M-score, Decoupling Level, propagation cost, largest
cycle), `input.tree.tracked`, `input.tree.traversals`, `input.tree.missing`,
`input.tree.produced`, `input.tree.records`, `input.tree.records-blocked`,
`input.tree.landing`, `input.tree.shell`, `input.tree.spills`,
`input.tree.git-head`, `input.tree.git-refs`, `input.tree.git-ranges`,
`input.tree.git-remote`, `input.tree.git-status`, `input.tree.git-worktrees`,
`input.tree.git-tags`, `input.tree.git-config`, `input.tree.git-index`,
`input.tree.git-history`, `input.tree.commit-meta` (identity fields, no body),
`input.tree.base-delta` (paths changed against a declared base, plus
`patch-id` over committed bytes), `input.tree.symbols`, `input.tree.external`,
`input.tree.staged` (index bytes), `input.tree.state`, `input.tree.forge`,
`input.tree.tool-verdict`, `input.tree.minted`, `input.tree.plan`,
`input.tree.captured` (a reduction, never a payload) and
`input.tree.review` (absent means never dispatched, the only arm to refuse on).

**Mediated-call surface** (`scope = "mediated_call"`, `batten hook`):
`input.call.command`, `input.call.segments`, `input.call.programs`,
`input.call.task-programs`, `input.call.step-programs`, `input.call.event`,
`input.call.operation`, `input.call.tool`, `input.call.arguments`,
`input.call.writes`, `input.call.lap-held`, `input.call.commit-stamp`,
`input.call.commit-unplaced`, `input.call.run-in-background`,
`input.call.background-max`, `input.call.final-message`,
`input.call.transcript` (a path, never a byte), `input.call.forge`,
`input.call.stop-repeat`, `input.call.permission-mode`, `input.call.cwd`,
`input.call.roots`, `input.call.home`, `input.call.host` and
`input.call.directives-owed`; plus the `facts` object.

**`input.call` is the envelope the harness handed over; `input.facts` is what
the boundary resolved about it.** A fact reached for under `call` reads
undefined and refuses nothing with its suite green. The facts are the call
schema's `facts` properties (`written`, `session-reads`, `frontmatter`,
`prospective`, `tasks`, `pinned-programs`, `extracted` and the rest).

**Read the three-valued keys by comparison.** `run-in-background` is `true`,
`false` or `null`: compare with `== true`. An empty collection is usually
could-not-look one level down; the exceptions where empty is an answer are
`git-worktrees` (`linked: []`), `records-blocked`, and `git-tags`/`git-index`
(answers even on a shallow clone). The Stop projections (`final-message`,
`transcript`, `stop-repeat`) are `null` on every other event.

**There is no instant key, by decision.** The clock is the boundary's: a row
declares the bound and the module receives a resolved verdict
(`Valid`/`Expired`/`Missing`), so the same instant over the same tree gives the
same bytes.

**Text never crosses into a module.** No span of session text, score or vector
reaches `input.*`; the engine may read text and reduce it to a typed fact
(a count, a boolean, a label from a closed set), and the module decides over
that.
