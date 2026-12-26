---
batten:
  governs:
    types: [rego]
---

# Policy tests: two tiers, the missing channel, and mutations

**Two test tiers, and the second is not optional.** The module's own `test_`
rules are the load-time tier; they pin the predicate (`batten step run
policy-test` runs them for every registered module and enabled preset). The
second tier is a `crates/batten/tests/*.rs` case calling, in process, the engine
function that BUILDS the input over a fixture tree, asserting the keys the
predicate reads are filled. A `with input as` case fabricates the very shape the
engine may be unable to produce, so it passes over a key nothing fills. The tier
never spawns the binary (`binary_spawn_ratchet`).

**`input.tree.missing` is the could-not-look channel; write the `missing`
clause.** A source that will not parse belongs there, and a module iterating only
`documents` reports green over a file it never read. `Absent` (never in the
acquisition set) and `Unparsed` (read and would not parse) stay distinct. A
module with no `missing` clause abstains (`RuleSkipped`), which nobody reads.
Confirm a channel with an unconditional arm (body `true`), never with an arm
over the channel itself.

**A graph builtin raises on a null graph, so guard it before the call.**
`graph.reachable`, `graph.reachable_paths` and `walk` answer transitive
questions; an absent seed yields an empty set, but a `null` graph is an
evaluation error that discards the whole module's document. Bind the graph
behind a type guard and let the rule be undefined:

```rego
task_graph := {name: depends_of(name) |
	some name, _ in input.tree.documents["mise.toml"].tasks
} if {
	is_object(input.tree.documents["mise.toml"].tasks)
}
```

**Module or preset:** an in-repo module by default; a preset only when the
predicate stays generic once the consumer's facts are pulled into `batten.toml`.

**Rego carries `#MUTANT` rows because cargo-mutants mutates Rust only.** A
module declares its mutations as `#MUTANT` rows, applied by `batten mutate
sweep`, and in `$MUTANT_GATES` it declares the suite they must redden
(`#MUTANT-SUITE crates/batten/tests/<x>.rs`); a mutation naming a case that does
not exist is reported. A tier driving only the FACT never installs the module, so
its rows survive and the survivor is the finding; `#MUTANT-OWNER <KEY>|<why>`
names who owes the tier and changes no exit code. **Choose a mutation that
discriminates**: one over a conjunct another conjunct already excludes survives.

**What these files do not gate:** `rules-drift` holds the input key lists to the
generated schemas in both directions, and nothing else here is held. A gate
cannot catch an author who does not read the rules.
