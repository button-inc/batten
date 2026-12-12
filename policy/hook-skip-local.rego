#MUTANT-SUITE policy:policy/hook-skip-local.rego
#MUTANT skip-assignment-unread|s@^\tsome word in segment.words$@\tsome word in []@|test_a_local_step_skip_is_refused
#MUTANT skip-pattern-unread|s@^\tregex.match(data.batten.patterns\["hook-step-skip-assignment"\], word)$@\tfalse@|test_the_retired_carve_is_refused_like_any_other
#MUTANT plumbing-commit-unread|s@^plumbing_commit(words) if git_subcommand(words) == "commit-tree"$@plumbing_commit(words) if false@|test_a_plumbing_commit_is_refused
#MUTANT branch-ref-unread|s@^\tgit_subcommand(words) == "update-ref"$@\tfalse@|test_a_branch_ref_written_by_hand_is_refused
# Switching a gate off for a local commit is a decision, not a flag (CLOUD-1340).
#
# MEASURED ON THE BRANCH THAT FILED IT, and the incident is the whole reason this
# exists rather than an argument for it. `hooks-wiring-check` refused; the session
# read the refusal as environmental and unfixable, set `HK_SKIP_STEPS` on three
# commits, wrote that false justification into two commit messages, and put a
# four-option menu to a human. `batten wiring reclaim -y` cleared the condition in
# one command. Nothing in this engine fired at any point: the variable is read by
# `hk`, which batten never sees, so the gate that was switched off had no way to
# say so.
#
# THE ASYMMETRY IS THE FINDING. `ci-suite-lane` already governs `HK_SKIP_STEPS`
# where CI sets it -- `input.tree.documents` over the workflow files, refusing a
# carve no other job answers -- so the DECLARED use is gated and the ad-hoc one
# was not. A variable a repository deliberately depends on in one place and
# refuses nowhere else is a hole shaped exactly like its own legitimate use, which
# is why this reads the mediated call rather than widening that row.
#
# WHY THIS IS A MODULE RATHER THAN A `shape` ROW. `refusal.rs` is explicit that a
# refusal composed from a consumer `[[rule]]` row carries no declared class and no
# token an admission could bind, so such a row could only ever be reached through
# `bypass_env` -- the password shape CLOUD-1051 retired on the ground that *the
# point of the admission mechanism is that the bare variable stops working*. A
# module raises a declared class, which is what makes the refusal one a reader can
# look up.
#
# AND THE CLASS DECLARES NO OVERRIDE, which is a decision rather than an omission
# and was reversed once while landing. The route drafted here read "the step
# cannot be satisfied at this commit -- it reads a generated file a LATER commit in
# the same sequence writes"; that case is REAL and was met three times on this
# branch, over `bench/suites/RESULTS.md` during a rebase. It is already served,
# though, by `--no-verify` plus the articulation block `commit check` requires
# (CLOUD-1278) -- gated, and leaving a record in the commit where a reviewer reads
# it. `shell edit refused` is the precedent for a class that refuses outright.
#
# So `--no-verify` is the route and this class has none, which also drops a
# `verdict-override-added` weakening the branch would otherwise have had to
# declare. That is the better trade in both directions: one object gets one
# authority, and the more visible mechanism is the one that survives.
#
# WHAT THIS DOES NOT CLOSE, for the same reason stated forwards: `--no-verify` is
# NOT judged here. `commit check` already refuses a commit that wrote a protected
# path with no block claiming it, and it caught this same session's `--no-verify`
# amend by noticing the block had been dropped. This closes the variable, which
# nothing read.
# METADATA
# description: |
#   Bound to the mediated-call surface: this module is `scope = "mediated_call"`,
#   so it reads `{call, facts}` and NOT the tree document. `ci-suite-lane` is the
#   tree-surface half over the same variable and they do not overlap -- one reads
#   a workflow file, this reads a command.
#   THE BRACKETS ARE NOT STYLE: the schema file carries a hyphen, so the dotted
#   form is a parse error reported as `invalid schema reference`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.hook_skip_local

import rego.v1

rules contains "hook skip unseen"

# NO CARVE ANY MORE (CLOUD-843). This module used to exempt the one spelling the
# `ci` job handed hk, `HK_SKIP_STEPS=test:bats`, so a local reproduction of that
# job was not refused. The step retired with the shell suite, so the exemption
# admitted a skip of nothing. The `ci` job's carve is now `batten-check`, and that
# is not exempted in its place: it is the step this module's own incident class
# reaches for. CI sets it in the workflow's `env:`, which never crosses the
# mediated-call surface, and `ci-suite-lane` judges it there.

violation contains {
	"rule": "hook skip unseen",
	"verdict": "hook skip unseen",
	"subjects": [{"count": 1}],
} if {
	# PER SEGMENT, NOT PER LINE (CLOUD-857). A real agent command is compound most
	# of the time, and the preset this sits beside carries the measured instance:
	# anchored on the whole command line, `git push --force` denied while
	# `cd /tmp && git push --force` was allowed, with a green suite over it.
	some segment in input.call.segments

	# THE ASSIGNMENT IS A WORD, WHICH IS WHY THIS READS `words` AND NOT
	# `programs`. `hook::is_env_assignment` is what the boundary uses to look
	# THROUGH an assignment when resolving the effective program, so `programs`
	# reports `git` for `HK_SKIP_STEPS=x git commit` and never the variable. The
	# tokens survive in `words` exactly as written, which is the surface that can
	# see this at all.
	some word in segment.words
	regex.match(data.batten.patterns["hook-step-skip-assignment"], word)
}

# The predicate's own tests. The anti-vacuity cases are the ones that matter: a
# module that only proved the deny fires would be satisfied by a build that
# refuses every command.
#
# EVERY CASE PASSES SEGMENTS AND AT LEAST ONE IS COMPOUND (CLOUD-857):
# `batten policy test` refuses a mediated-call module whose cases all pass a bare
# command.
test_a_local_step_skip_is_refused if {
	some _ in violation with input as {"call": {"segments": [{
		"words": ["HK_SKIP_STEPS=hooks-wiring-check", "git", "commit", "-m", "x"],
		"raw": "HK_SKIP_STEPS=hooks-wiring-check git commit -m x",
		"terminator": null,
	}]}}
}

test_a_step_skip_in_a_compound_command_is_refused if {
	some _ in violation with input as {"call": {"segments": [
		{"words": ["git", "add", "-A"], "raw": "git add -A", "terminator": "&&"},
		{
			"words": ["HK_SKIP_STEPS=batten-check", "git", "commit", "-m", "x"],
			"raw": "HK_SKIP_STEPS=batten-check git commit -m x",
			"terminator": null,
		},
	]}}
}

# THE RETIRED EXEMPTION IS GONE, NOT KEPT AS DEAD SURFACE (CLOUD-843). The spelling
# this module once admitted names a step that no longer exists, so it is judged like
# any other skip.
test_the_retired_carve_is_refused_like_any_other if {
	some _ in violation with input as {"call": {"segments": [{
		"words": ["HK_SKIP_STEPS=test:bats", "mise", "run", "ci"],
		"raw": "HK_SKIP_STEPS=test:bats mise run ci",
		"terminator": null,
	}]}}
}

# THE CI JOB'S CURRENT CARVE IS NOT EXEMPTED EITHER: it is set in the workflow's
# `env:`, which this surface never sees, and typed locally it is the incident.
test_the_ci_jobs_carve_typed_locally_is_refused if {
	some _ in violation with input as {"call": {"segments": [{
		"words": ["HK_SKIP_STEPS=batten-check", "mise", "run", "ci"],
		"raw": "HK_SKIP_STEPS=batten-check mise run ci",
		"terminator": null,
	}]}}
}

# A LIST IS JUDGED LIKE A SINGLE STEP. Restored after round 2 dropped it with the
# `ci` carve (CLOUD-843): the retired spelling with a step appended was the case
# that proved no prefix of the value escapes, and the pattern reads the whole word.
test_the_carve_with_a_step_appended_is_refused if {
	some _ in violation with input as {"call": {"segments": [{
		"words": ["HK_SKIP_STEPS=test:bats,batten-check", "mise", "run", "ci"],
		"raw": "HK_SKIP_STEPS=test:bats,batten-check mise run ci",
		"terminator": null,
	}]}}
}

test_an_ordinary_commit_is_allowed if {
	count(violation) == 0 with input as {"call": {"segments": [{
		"words": ["git", "commit", "-m", "x"],
		"raw": "git commit -m x",
		"terminator": null,
	}]}}
}

# ANOTHER VARIABLE IS NOT THIS ONE. The pattern is anchored at its left edge, so a
# name that merely ends in the same letters does not reach it.
test_another_assignment_is_not_judged if {
	count(violation) == 0 with input as {"call": {"segments": [{
		"words": ["RUST_LOG=debug", "git", "commit", "-m", "x"],
		"raw": "RUST_LOG=debug git commit -m x",
		"terminator": null,
	}]}}
}

test_a_quoted_mention_is_not_an_invocation if {
	count(violation) == 0 with input as {"call": {"segments": [{
		"words": ["echo", "set HK_SKIP_STEPS=x to skip a step"],
		"raw": "echo \"set HK_SKIP_STEPS=x to skip a step\"",
		"terminator": null,
	}]}}
}

# A COMMIT NO HOOK EVER JUDGED (CLOUD-2847). `git commit-tree` writes a commit
# object, and `git update-ref refs/heads/<b>` moves a branch onto it, without
# `pre-commit` or `commit-msg` ever running. Measured on #1276: a subagent refused
# a worktree built two branches this way and pushed 18 commits that no
# commit-time gate had seen, and nothing here fired. It is the variable's hole by
# another route, so it raises the same class, which declares no override. The
# route is a clone with hooks installed and `git commit` / `git cherry-pick`.
violation contains {
	"rule": "hook skip unseen",
	"verdict": "hook skip unseen",
	"subjects": [{"count": 1}],
} if {
	some segment in input.call.segments
	plumbing_commit(segment.words)
}

valued_global := {"-C", "-c", "--git-dir", "--work-tree", "--namespace"}

# The subcommand of a `git` invocation: the first word after `git` that is
# neither a global option nor the value of one that takes a value, so
# `git -C dir commit-tree` reads as `commit-tree`.
git_subcommand(words) := words[k] if {
	some i
	git_word(words[i])
	some k
	k > i
	not startswith(words[k], "-")
	not valued_global[words[k - 1]]

	# `numbers.range` counts DOWN when its bounds cross, so for `k == i + 1` it
	# would yield `i + 1, i` and judge `git` itself; the bounds are re-checked.
	count([m |
		some m in numbers.range(i + 1, k - 1)
		m > i
		m < k
		not global_word(words, m)
	]) == 0
}

git_word(w) if w == "git"

git_word(w) if endswith(w, "/git")

global_word(words, m) if startswith(words[m], "-")

global_word(words, m) if valued_global[words[m - 1]]

plumbing_commit(words) if git_subcommand(words) == "commit-tree"

plumbing_commit(words) if {
	git_subcommand(words) == "update-ref"
	not deletes(words)
	some w in words
	startswith(w, "refs/heads/")
}

deletes(words) if {
	some w in words
	w in {"-d", "--delete"}
}

test_a_plumbing_commit_is_refused if {
	some _ in violation with input as {"call": {"segments": [{
		"words": ["git", "commit-tree", "abc", "-p", "HEAD", "-m", "x"],
		"raw": "git commit-tree abc -p HEAD -m x",
		"terminator": null,
	}]}}
}

test_a_plumbing_commit_behind_a_directory_option_is_refused if {
	some _ in violation with input as {"call": {"segments": [
		{"words": ["cd", "/tmp"], "raw": "cd /tmp", "terminator": "&&"},
		{
			"words": ["git", "-C", "/tmp/clone", "commit-tree", "abc", "-m", "x"],
			"raw": "git -C /tmp/clone commit-tree abc -m x",
			"terminator": null,
		},
	]}}
}

test_a_branch_ref_written_by_hand_is_refused if {
	some _ in violation with input as {"call": {"segments": [{
		"words": ["git", "update-ref", "refs/heads/feat", "abc"],
		"raw": "git update-ref refs/heads/feat abc",
		"terminator": null,
	}]}}
}

test_deleting_a_ref_is_left_to_the_git_preset if {
	count(violation) == 0 with input as {"call": {"segments": [{
		"words": ["git", "update-ref", "-d", "refs/heads/feat"],
		"raw": "git update-ref -d refs/heads/feat",
		"terminator": null,
	}]}}
}

test_a_note_ref_is_not_refused if {
	count(violation) == 0 with input as {"call": {"segments": [{
		"words": ["git", "update-ref", "refs/notes/x", "abc"],
		"raw": "git update-ref refs/notes/x abc",
		"terminator": null,
	}]}}
}

test_a_log_mentioning_the_word_is_not_refused if {
	count(violation) == 0 with input as {"call": {"segments": [{
		"words": ["git", "log", "--grep", "commit-tree"],
		"raw": "git log --grep commit-tree",
		"terminator": null,
	}]}}
}

deny contains message if {
	some v in violation
	message = v.verdict
}
