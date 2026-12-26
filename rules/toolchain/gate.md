---
batten:
  governs:
    paths: ["hk.pkl", ".prettierignore", "taplo.toml", ".taplo.toml"]
---

# The gate: hk, the formatters, and the task layer

**The pre-commit hook runs the gate; commit-msg validates the subject.** Run
`mise run ci` locally rather than meeting a failure at commit time. Every git
hook links to the batten binary, dispatched through `[hook.git]`, never `hk
install`'s generated hook (it calls `hk` bare, which does not resolve where
mise's shims are off PATH); the dispatcher refuses to re-enter a running gate.

**Every config format is formatted and validated in the gate:** `taplo` (TOML),
`pkl` + `pkl format` (`hk.pkl`, so a malformed gate fails at check time),
`prettier` (Markdown; `CHANGELOG.md` is in `.prettierignore` because release-plz
owns it), `actionlint` (workflows), `shfmt` and `shellcheck` over the shell
programs still standing. Never hand-format; run `mise run fmt`.

**The task layer mirrors that reach.** `mise run lint` fans out to
`lint:clippy`, `lint:fmt`, `lint:toml` and `lint:actions` by `depends`, each
runnable alone. `mise run fix` is its partner — `clippy --fix`, then the derived
artifacts (`completions`, `man`, `schema`), then every formatter — sequentially,
because those stages contend on the target-dir lock and rewrite each other's
bytes. `fmt` is the formatters-only subset, `hk fix --all` over the gate's fixer
steps alone: `hk.pkl` hands the `fix` hook a fixer subset, and
`fix-selection-complete` gates the two in both directions, the routed set
derived from the manifest's own `fmt:*` tasks.

**Two commands are single-definition on purpose:** hk's `cargo-fmt` and
`cargo-clippy` steps run `mise run lint:fmt` and `mise run lint:clippy`, so the
hook and the task cannot disagree. Step selectors stay upstream's (`actionlint`,
`taplo` and `taplo_format` already glob their files, all `check_first`);
re-declaring one is a second authority.

**`lint:toml` feeds taplo `git ls-files '*.toml'`** rather than letting it walk
the tree: `target/` holds deliberately corrupt TOML fixtures, and a gate that
fails on its own test data gets switched off.

**`mise run test` is `test:cargo`.** The shell suite retired onto compiled tiers
under `crates/batten/tests/it`; shell programs still standing are a retiring
layer (`rules/toolchain/shell-gates.md`), never a licence to keep one alive by
editing it.
