# Facts: a lazy graph over streams and other facts

Read when: adding a fact, changing how one is acquired, or adding a gate surface.

## Requirement

Every fact is materialised lazily out of a graph. A fact derives from streams,
from other facts, or from both. It resolves only when a consumer reaches it,
once, and as soon as its inputs are available on the async runtime. How long a
tool takes never changes a fact's value. Every gate surface reads facts by the
same route.

## Choice

The closed list of facts in `crates/batten-facts` (`facts`), each classed by cost
and by the surface it is available on.

## Stands on

## Not demanded

Building the runtime here. A library for incremental computation may serve, if
it takes async stream inputs and its results can be backed by evidence that
outlives the process. A 2026-12-17 search found such libraries; none was checked
against those two conditions.

## Why

- At `ba6c13604` no fact declares its inputs. What a call needs is worked out
  from the policy bundles' read sets instead.
- Facts are produced by three routes: the hook, the tree rules, and the step and
  landing keys.
- On the hook path facts are resolved before the first rule reads them. A warm
  hook call measured 34 to 40 ms against a 10 ms target (2026-12-17).

## Built and not built

- Built: the closed list, the two-axis class, the read sets.
- Decided, not built: inputs declared per fact as data; the class derived from
  the inputs' classes; one keyed node per fact, resolved once; one route for
  every surface.

## Revisit when

One fact read by both the hook and the landing loop through one node cannot be
built without landing-only code. That experiment has not been run.

## Check

- gate: fact read loose

Owed: a build error for a fact that reads an undeclared input; a test that each
class equals the meet of its inputs' classes; a cycle test; opens equal distinct
sources (`mem:doctrine/design-invariants`, item 2).
