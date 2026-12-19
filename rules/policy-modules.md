---
batten:
  governs:
    types: [rego]
---

# Authoring a policy module

These load when you write or edit a `.rego` module — `policy/*.rego` here, or a
preset under `crates/batten/src/policy/presets/**`. The shape and `[[pattern]]`
rules are refused at LOAD, so a module breaking one fails and says why; the rest
is authoring judgement. The parts: `rules/policy-inputs.md` (which keys exist),
`rules/policy-commands.md` (reading the argv), `rules/policy-tests.md` (tiers,
the missing channel, mutations).

## Landing the edit: the first write to a registered module is refused

A registered module is protected by derivation from the `[[rule]]` table, not
by a glob in `protected`. The refusal (`path write refused`,
`protected-mutation`) redirects to "change it in a pull request", which names a
review process, not a tool that writes rego, so writing the path directly is the
only route and the override's precondition verbatim:

```
batten override request --rule protected-mutation \
  --verdict "path write refused" --subject policy/<module>.rego
# stdin, one line each: precondition=… lost=… rejected-route=…
# then ONE yes/no to the owner through the host's question tool, naming
# `protected-mutation policy/<module>.rego`, with an `Admit…` option
batten override spend --admission <address> --rule protected-mutation \
  --verdict "path write refused" --subject policy/<module>.rego
```

The owner opens it, never the agent: `spend` admits only when
`.batten/asked.jsonl` holds the owner's affirming answer naming the same rule,
verdict and path. `spend` prints a self-verifying `Admits-*` block for the
commit message. Run `batten step run policy-test` before the commit. **A refusal
whose declared route you decline to take is a decision you owe an answer for,
not a wall**: never file the fix as a new row and call the module unwritable.

## The shape

| name                    | what it is                                                |
| ----------------------- | --------------------------------------------------------- |
| `data.batten.rules`     | the predicate ids this module declares — a `contains` set |
| `data.batten.violation` | the findings, each carrying the `rule` id it belongs to   |
| `data.batten.deny`      | the composed set the engine reads                         |

Deny-first: a module adds refusals and can never allow what anything refuses.
The one other output, `data.batten.preapprove`, names ids from this module's own
`rules` the host need not ask about; it is read only on `PreToolUse` after the
whole answer was `Allow`, so it turns a prompt into a grant and never a refusal
into anything. **A predicate id is a string literal inside its `violation`
rule**, never derived from a rule name.

## A refusal is `{rule, verdict, subjects}` — there is no `msg`

```rego
violation contains {
	"rule": "shell-rule-retired",
	"verdict": "shell edit refused",
	"subjects": [{"path": path}],
} if { ... }
```

`verdict` is a token a `[[verdict]]` row declares; its prose lives there.
Refused at load: binding `msg`, raising an undeclared or tombstoned token,
composing a verdict with `sprintf`, and a `[[verdict]]` row nothing raises.
`subjects` are ordered tagged pointers (`{path}`, `{path, line}`, `{count}`,
`{artifact}`), never prose; the first path-bearing one is the finding's pointer.
`"counted": true` journals each blocking firing for `batten doctor gaps`.

## Patterns come from `[[pattern]]`, never inline

An inline regex is refused at load; a pattern is a row read as
`data.batten.patterns["<id>"]`, one concept, one spelling. **Never build a
predicate on text a round trip rewrites** (a tracker wraps keys in markup), and
**never spell a threshold or a range as a pattern** — it is a value in config.
Prefer a fact every tracker stamps (a creation instant compared as fixed-width
ISO-8601) over key ordinals.

**A preset is exempt, and in a preset you write the literal inline.** A
`[[pattern]]` row is consumer config; a preset reaches consumers who wrote none,
where the lookup is undefined and the rule decides nothing while loading clean.
`crates/batten/tests/it/policy_presets.rs` runs a preset as a consumer gets it;
give your own compiled tier the same empty vocabulary (`patterns: &[]`).
