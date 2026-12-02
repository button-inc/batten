# CI confirms what `verify` proved, over THIS repository's own wiring
# (CLOUD-1161).
#
# The consumer half of `ci-local-parity`'s retirement. The generic half — what a
# run costs, and whether a declared trigger can reach a job — ships as the
# `ci-hygiene` preset, because it is true of the practice. Everything here names
# something only this repository has: a required-check roster, a task called
# `verify`, a fan-in called `final`, the branch prefixes two bots land on, the
# ecosystems this tree maintains. Non-negotiable rule 1 is what keeps them out of
# the core, and the split is the whole reason there are two files.
#
# WHAT THE RETIRED PROGRAM'S HEADER NUMBERED, and what it did not. That header
# numbers seventeen properties; the body reuses four of those numbers for
# DIFFERENT predicates and carries two the header never lists. Reading the body's
# labels as the header's is how a port silently drops a property, so this module
# is organised by what each clause decides and cites the header's number only
# where the two agree.
#
# THE ONE PREDICATE THAT DID NOT COME HERE, stated rather than left to be
# noticed. The foreign-runner second-spelling check read `mise tasks info
# test:cargo --json` — mise's own answer about its own task graph. A policy
# module cannot spawn, and the only substitute available here is re-parsing
# `mise.toml`, which is exactly the second authority the retired program refused
# at its own `:881-885`: "a second parser is a second authority on a body mise
# already owns." So that predicate stays a mise task
# (`[tasks."cargo-spelling"]`), where mise answers for itself, rather than being
# re-derived in Rego. It is the one clause of the retired program that is not in
# this file, and it is absent on purpose.
#
#MUTANT-OWNER CLOUD-989|the mutation applies and alters reachable code, and the case it names cannot observe the change — a downstream guard or a second arm masks it. That is a defect in the DECLARATION, which `SURVIVED` mis-attributes to the suite; CLOUD-989's fork is what reports it correctly, and these are the live instances its own acceptance says it lacked
#MUTANT spend-declaration-unread|s@^\ttrim_space(reason) != ""$@\tfalse@|a_workflow_that_declares_its_spend_is_neither_leased_nor_rostered
#MUTANT roster-may-miss-a-job|s@not job_in_roster(name)@false@|a_pull_request_job_missing_from_the_roster_is_refused
#MUTANT roster-may-name-a-ghost|s@not roster_name_has_a_job(name)@false@|a_roster_name_matching_no_job_is_refused
#MUTANT dependabot-may-return|s@not dependabot_absent@false@|a_returned_dependabot_config_is_refused
#MUTANT cache-path-may-carry-the-base|s@^\tpath_varies_between_runs(step)$@\tfalse@|a_cached_path_carrying_an_expression_is_refused
#MUTANT lander-may-not-abandon|s@not lander_calls_abandon@false@|a_lander_that_never_abandons_is_refused
#MUTANT cover-may-be-asserted-unchecked|s@\tnot covering_holds(task, covering)@\tfalse@|a_declared_cover_whose_bodies_no_longer_hold_is_refused
#MUTANT cover-may-skip-the-reach|s@\tlane_reaches(covering)@\ttrue@|a_covered_lane_verify_never_reaches_is_still_refused
#MUTANT both-lanes-may-be-named|s@\tnames_the_covering_lane(list, covering)@\tfalse@|a_depends_list_naming_a_lane_and_its_cover_is_refused
#MUTANT leg-may-go-unseen|s@^\tnot leg_reached(task, leg)$@\tfalse@|a_ci_leg_verify_never_runs_is_refused
#MUTANT called-workflow-may-go-unseen|s@^\tcalls(caller, name) == path$@\tfalse@|a_task_a_called_workflow_runs_verify_does_not_is_refused
#MUTANT include-legs-may-go-unseen|s@^\tsome entry in object.get(job, \["strategy", "matrix", "include"\], \[\])$@\tsome entry in []@|an_include_shaped_leg_verify_never_runs_is_refused
#MUTANT a-delegated-task-may-reach-the-leg|s@^\tnot startswith(line, "mise run ")$@\ttrue@|a_leg_named_only_by_a_delegated_task_is_refused
#MUTANT approximation-may-be-asserted-unchecked|s@\tapproximation_holds(task, entry)@\ttrue@|an_approximation_whose_bodies_no_longer_share_the_triple_is_refused
#MUTANT approximation-may-skip-the-reach|s@\tlane_reaches(entry.by)@\ttrue@|an_approximator_verify_never_reaches_is_still_refused
#MUTANT approximated-task-may-run-nowhere|s@\tnot approximated_task_runs_in_ci(task)@\tfalse@|a_declared_approximation_for_a_task_no_job_runs_is_refused
#
#MUTANT dist-list-unread|s@\tnot provisions_from_a_list(job)@\tfalse@|a_release_leg_that_installs_everything_is_refused
#MUTANT sequence-body-unread|s@^\ttext := concat(@\ttext := "" # concat(@|a_sequence_body_is_read_entry_by_entry
#MUTANT bare-cargo-statement-unread|s@^\tstartswith(trimmed, "cargo ")$@\tfalse@|a_test_cargo_body_that_is_the_statement_is_read
#MUTANT wrapped-cargo-statement-unread|s@^\tstartswith(cmd, "cargo ")$@\tfalse@|a_test_cargo_body_the_step_cache_wraps_is_read
#MUTANT wrapper-read-as-the-statement|s@^\tnot contains(trimmed, " -- step ")$@\ttrue@|a_test_cargo_body_the_step_cache_wraps_is_read
#
#MUTANT rogue-release-path-poster|s@^\tnot release_path_poster\[path\] == name$@\tfalse@|only_the_predicate_posts_release_path
#MUTANT early-latest-admitted|s@^\tnot latest_allowed(path, name, i)$@\tfalse@|latest_is_set_only_after_the_fast_forward
#MUTANT main-writer-unserialised|s@^\tnot serialised(job)$@\tfalse@|every_main_writer_is_serialised
#MUTANT clobber-unguarded|s@^\tnot guarded_before(path, name, i)$@\tfalse@|every_clobber_is_draft_guarded_and_every_delete_is_discard
#MUTANT workflow-creates-tag|s@^\twrites_a_tag(step_text(step))$@\tfalse@|no_workflow_creates_a_release_tag
#MUTANT freeze-check-dropped|s@^\tnot contains(job_text(path, name), "release in-flight")$@\tfalse@|every_lander_and_the_cut_check_the_freeze
#MUTANT cut-ungated|s@^\tnot contains(job_text(path, name), gate)$@\tfalse@|the_cut_and_release_pr_are_gated_on_settings
#MUTANT release-pr-ungated|s@^\tnot contains(job_text(path, name), "release settings")$@\tfalse@|the_cut_and_release_pr_are_gated_on_settings
#MUTANT land-checks-out-sha|s@^\tnot checks_out_main(job)$@\tfalse@|land_checks_out_main_and_patches_with_the_pat
#MUTANT land-patch-unprivileged|s@^\tnot uses_the_pat(step)$@\tfalse@|land_checks_out_main_and_patches_with_the_pat
#MUTANT second-dispatcher|s@^\tpath != ".github/workflows/auto-release-land.yml"$@\tfalse@|only_the_cut_dispatches_release_artifacts
#MUTANT predicate-from-head|s@^\tnot graded_by_the_trunk(step)$@\tfalse@|ci_grades_with_mains_predicate
#MUTANT predicate-on-merge-ref|s@^\tnot names_the_head_sha(step)$@\tfalse@|ci_grades_the_pr_head_sha
#MUTANT cleanup-on-land-failure|s@^\t"bake" in needs_of(job)$@\tfalse@|cleanup_runs_only_on_build_failure
#MUTANT final-ignores-unverified-pin|s@^\tnot final_sealed$@\tfalse@|final_fails_on_an_unverified_pin_before_b2
#MUTANT publish-without-prerelease|s@^\tpublishes_bare(step_text(step))$@\tfalse@|a_publish_or_draft_without_its_flag_is_refused
#MUTANT bump-push-unprivileged|s@^\tnot pushes_with_the_pat(step)$@\tfalse@|the_cut_pushes_the_bump_with_the_pat
#MUTANT freeze-disarmed|s@^\tnot input.tree.documents\["batten.toml"\].engine.source$@\tfalse@|every_release_pin_arms_the_freeze
#MUTANT source-pin-arms-the-freeze|s@^\tnot input.tree.documents\["batten.toml"\].engine.source$@\ttrue@|a_source_pin_arms_no_freeze
#MUTANT env-fork-unread|s@^\tregex.match(data.batten.patterns\["ci-discriminator-read"\], env_text(value))$@\tfalse@|an_env_value_that_forks_on_ci_is_refused
#MUTANT vars-fork-unread|s@^\treads_ci(vars_value)$@\tfalse@|a_vars_value_that_forks_on_ci_is_refused
#MUTANT task-env-fork-unread|s@^\treads_ci(task_value)$@\tfalse@|a_task_env_value_that_forks_on_ci_is_refused
#MUTANT table-form-unread|s@^env_text(value) := object.get(value, "value", "") if is_object(value)$@env_text(value) := "" if is_object(value)@|a_table_form_env_value_that_forks_on_ci_is_refused
#MUTANT callee-lease-unread|s@^\t\tjob.steps\[0\].name == lease_step_name$@\t\ttrue@|a_called_workflow_that_skips_the_lease_is_refused
#MUTANT caller-named-as-its-own-check|s@^\tnot calls(path, key)$@\ttrue@|a_job_calling_a_workflow_that_asks_the_lease_is_clean
#MUTANT-SUITE crates/batten/tests/it/ci_parity.rs

# METADATA
# description: |
#   Bound to the TREE surface: `scope = "tree"`, so it reads the tree document
#   and never the mediated `{call, facts}` shape.
#   THE BRACKETS ARE NOT STYLE: the schema file carries a hyphen, so the dotted
#   form is a parse error reported as `invalid schema reference`.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-input.schema"]
package batten.ci_parity

import rego.v1

rules contains "job run other"

rules contains "check list other"

rules contains "release open early"

rules contains "bound cover partial"

rules contains "job wire missing"

rules contains "lease ask missing"

rules contains "check grade twice"

rules contains "branch watch missing"

rules contains "cargo spelling wrong"

rules contains "path reach dead"

rules contains "job list loose"

rules contains "release ship other"

rules contains "manifest state unseen"

# --- the manifest, and the guard ----------------------------------------------

# THE MANIFEST IS NOT BOUND TO A TOP-LEVEL RULE, AND THAT IS A MEASURED REPAIR
# RATHER THAN A STYLE CHOICE.
#
# This read was `manifest := input.tree.documents["mise.toml"]` and **this module
# was silent over this repository's own tree for as long as that line stood** —
# every predicate, including one whose body is `true`. Measured 2026-09-04 over
# the compiled engine: a top-level rule whose VALUE carries a `deny` key at any
# depth silences the whole module, and `mise.toml` declares `[tasks.deny]`
# (cargo-deny). Confirmed with an UNCONDITIONAL arm, which is the only probe that
# can tell a silent module from a clean tree: with `[tasks.deny]` present the arm
# said nothing, and with that one block removed it spoke and a real finding
# appeared beside it. `opa eval` over the identical input returns the expected
# findings, so the divergence is the engine's evaluator rather than the policy.
#
# `.env` IS SAFE AND `.tasks` IS NOT, which is why this is two reads rather than
# one: the env table carries no `deny` key and the task table carries it
# directly. So the env half stays bound and every task read is inlined at its
# use site. Do not re-collapse them.
#
# WHAT THIS COST, because it is the whole reason the comment is this long. The
# properties in this module are `job run other`, the required-check roster in
# both directions, the fan-in wiring, and the lease-before-spending precondition
# — and a gate that passes because it is dead is byte-identical, on the decision
# surface, to a gate that passed. The suite could not see it either: the fixture
# manifest in `crates/batten/tests/it/ci_parity.rs` declared no `deny` task, so
# every case was green over a shape that cannot trigger it. That fixture now
# declares one, which is the regression term.
manifest_env := input.tree.documents["mise.toml"].env

# A repository with no `verify` task is answering for nothing here. The guard
# matters for `hk-fix-selection`'s measured reason: an unguarded module reported
# seven findings against a fixture carrying a copy of the config and none of its
# subjects.
governed if input.tree.documents["mise.toml"].tasks.verify

# WHAT `mise run verify` ACTUALLY RUNS, and it is TWO blocks rather than one.
# `verify` is a dependency-free exit-code mapper since CLOUD-407 and the gate set
# moved to `verify:gated`; a reader that follows only the first hop reports every
# one of those tasks as CI-only. That is a false alarm rather than a missed one,
# but it fires on every commit, which is its own defect.
#
# The hop is spelled out rather than chased generically, for the retired
# program's stated reason: `verify` names its successor in exactly one place, a
# third link would break this loudly, and an evaluator that followed `mise run`
# calls transitively would be a second authority on the task graph mise owns.
verify_named := concat("\n", [
	task_run("verify"),
	concat(" ", object.get(input.tree.documents["mise.toml"].tasks, ["verify", "depends"], [])),
	task_run("verify:gated"),
	concat(" ", object.get(input.tree.documents["mise.toml"].tasks, ["verify:gated", "depends"], [])),
	# `verify:gated` is one ordered fan since CLOUD-2904, and its first member
	# `verify:tiers` holds the `step graph run` line tiers 1 and 2 are; without
	# this hop no group was found and every task those tiers run read CI-only.
	task_run("verify:tiers"),
	# The fan's second member, the dist leg (`dist:lap`, `sbom-binary`,
	# `sbom-binary-check`), which `dist.yml` runs as jobs.
	task_run("verify:dist"),
])

# A STEP GRAPH IS WHAT THOSE BLOCKS RUN, TOO (CLOUD-2785). Tiers 1 and 2 moved
# out of the `verify:gated` array into `[[step]]` rows that `step graph run
# <group>` schedules, so a task those rows start is a task verify runs. One hop,
# for the reason above: a `step graph run <group>` fragment in the text verify
# runs names a group, and each row of that group contributes its `run` argv. A
# row in a group no such line names contributes nothing.
#
# A LINE NAMES SEVERAL GROUPS SINCE CLOUD-2789 (`step graph run verify-1
# verify-2=2 …`): every word before the first flag is a group, a `NAME=N`
# bound read as its NAME.
graph_groups contains group if {
	some at in indexof_n(verify_named, "step graph run ")
	line = split(substring(verify_named, at + count("step graph run "), -1), "\n")[0]
	words := [trim(word, "\"") | some word in split(line, " ")]
	some i, word in words
	word != ""
	not startswith(word, "-")
	not flag_before(words, i)
	group = split(word, "=")[0]
}

# Whether a flag comes before word `i` of a `step graph run` line.
flag_before(words, i) if {
	some j, earlier in words
	j < i
	startswith(earlier, "-")
}

graph_runs := [concat(" ", row.run) |
	some row in object.get(object.get(input.tree.documents, "batten.toml", {}), "step", [])
	row.group in graph_groups
	is_array(row.run)
]

verify_text := concat("\n", array.concat([verify_named], graph_runs))

# --- the workflows ------------------------------------------------------------

workflow[path] := doc if {
	some path, doc in input.tree.documents
	is_object(doc.jobs)
}

triggers(path) := t if {
	t = workflow[path].on
	is_object(t)
}

on_pull_request(path) if _ = triggers(path).pull_request

# A check-run's name is the job's `name:`; a matrix leg gets the leg appended in
# parentheses, which no committed text can expand. Comparison is therefore over
# the BASE name — enough to catch a job added, removed or renamed, which is what
# rots a hand-maintained list.
base_name(name) := trim_space(split(name, "(")[0])

# A WORKFLOW THAT DECLARES ITS SPEND (CLOUD-2903), as `ci-hygiene` reads it: a
# workflow-level `env: CI_SPEND_AUTHORISED: "<why>"`, non-blank. Such a workflow
# runs on every push, drafts included, and is not a landing check: the lease
# would cancel exactly the runs it exists for, and the roster would make every
# land wait on it. Read per workflow, never by name.
spend_authorised(path) if {
	reason := workflow[path].env.CI_SPEND_AUTHORISED
	is_string(reason)
	trim_space(reason) != ""
}

# The workflow a job calls with a job-level `uses: ./<path>`, as the key its
# document is held under (CLOUD-2554). Such a job has no steps of its own: its
# runs are the called workflow's jobs, named `<caller> / <callee job>`.
calls(path, name) := callee if {
	ref = workflow[path].jobs[name].uses
	startswith(ref, "./")
	callee := substring(ref, 2, -1)
}

# --- every task CI runs is one `verify` runs (header property 3) --------------
#
# AND ONLY FROM A JOB THIS MACHINE COULD HAVE RUN. The property's premise is that
# a free local run would have caught it, and that is false for a job on an OS the
# author is not — there is no local Windows — so applied there it is not a parity
# check but a prohibition on cross-OS jobs.
#
# The exemption is an ALLOWLIST OF FOREIGN LABELS rather than of Linux ones, and
# the direction is the whole correctness of it: exempting anything that is not
# `ubuntu-*` would also exempt `self-hosted`, a matrix expression, and any label
# nobody has classified — switching the property off for jobs it should judge.

foreign_runner(runner) if startswith(runner, "windows-")

foreign_runner(runner) if startswith(runner, "macos-")

# A REUSABLE WORKFLOW RUNS ON THE PULL REQUEST ITS CALLER RUNS ON (CLOUD-2789).
# `dist.yml` is `on: workflow_call` alone, and `rust.yml`, a `pull_request`
# workflow, calls it with a job's `uses:`; read by its own trigger it ran on no
# pull request, so its seven legs' tasks were invisible to the local-versus-CI
# check while they gated every one. One hop, the depth this tree calls at: Rego
# refuses a recursive rule, and a second hop is a clause of the same shape.
runs_on_pull_request(path) if on_pull_request(path)

runs_on_pull_request(path) if {
	some caller, _ in workflow
	on_pull_request(caller)
	some name, _ in workflow[caller].jobs
	calls(caller, name) == path
}

judged_job(path, name) if {
	runs_on_pull_request(path)
	not foreign_runner(object.get(workflow[path].jobs[name], "runs-on", ""))
}

# The `run:` scalars, never the prose. These files carry long comments that name
# tasks in order to explain why they are ABSENT, and a gate that fires on its own
# documentation is a gate people delete.
# A PARTIAL SET RATHER THAN A FUNCTION, and the difference is not style: a job
# runs many tasks, and a Rego function that bound more than one output faults at
# evaluation rather than returning them. The pair carries the workflow so the
# finding can point at it.
ci_task_used contains [path, task] if {
	some path, _ in workflow
	some name, _ in workflow[path].jobs
	judged_job(path, name)
	some step in workflow[path].jobs[name].steps
	some fragment in regex.find_n(data.batten.patterns["mise-run-task"], step.run, -1)
	task = split(fragment, " ")[2]
}

violation contains {
	"rule": "job run other",
	"verdict": "task run missing",
	"subjects": [{"path": path}, {"artifact": task}],
} if {
	governed
	some [path, task] in ci_task_used
	not contains(verify_text, task)
	not covered_by_a_lane_verify_runs(task)
	not approximated_by_a_lane_verify_runs(task)
	not run_by_a_hook_step_verify_runs(task)
}

# --- by group, in both directions (CLOUD-2974) --------------------------------
#
# A JUDGED JOB RUNS GROUPS OF THE TABLE. A `run:` line that starts a check names
# a group (`step graph run <group>…`), never a task or a single row. Setup and
# the forge seal are not checks and are not judged here.

# A TABLE WITH NO GROUP HAS NOTHING FOR A JOB TO CALL, so a job running a task
# there is judged by `task run missing` alone.
table_groups contains row.group if {
	some row in object.get(object.get(input.tree.documents, "batten.toml", {}), "step", [])
	is_string(row.group)
}

exempt_job(name) if {
	some entry in split(object.get(manifest_env, "CI_EXEMPT_CHECKS", ""), ",")
	entry != ""
	not endswith(entry, "*")
	base_name(name) == trim_space(entry)
}

exempt_job(name) if {
	some entry in split(object.get(manifest_env, "CI_EXEMPT_CHECKS", ""), ",")
	endswith(entry, "*")
	startswith(name, trim_suffix(entry, "*"))
}

job_name(path, key) := object.get(workflow[path].jobs[key], "name", key)

judged_run contains [path, key, step.run] if {
	some path, _ in workflow
	some key, _ in workflow[path].jobs
	judged_job(path, key)
	not exempt_job(job_name(path, key))
	some step in workflow[path].jobs[key].steps
	is_string(step.run)
}

line_groups(line) := {split(word, "=")[0] |
	at := indexof(line, "step graph run ")
	at >= 0
	words := [trim(w, "\"") | some w in split(split(substring(line, at + count("step graph run "), -1), "\n")[0], " ")]
	some i, word in words
	word != ""
	not startswith(word, "-")
	not flag_before(words, i)
}

# A `mise run <task>` whose task is setup (`build:debug`) or the engine itself
# (`batten`, whose arguments are then the step), matched word by word.
runs_a_setup_task(line) if {
	words := split(line, " ")
	some i, word in words
	word == "mise"
	words[i + 1] == "run"
	words[i + 2] in {"build:debug", "batten"}
}

check_other_than_group(line) if {
	regex.match(data.batten.patterns["mise-run-task"], line)
	not runs_a_setup_task(line)
}

check_other_than_group(line) if contains(line, "step run ")

violation contains {
	"rule": "job run other",
	"verdict": "job table missing",
	"subjects": [{"path": path}, {"artifact": key}],
} if {
	governed
	count(table_groups) > 0
	some [path, key, line] in judged_run
	check_other_than_group(line)
}

violation contains {
	"rule": "job run other",
	"verdict": "job table missing",
	"subjects": [{"path": path}, {"artifact": group}],
} if {
	governed
	some [path, _, line] in judged_run
	some group in line_groups(line)
	not group in table_groups
}

ci_groups contains group if {
	some [_, _, line] in judged_run
	some group in line_groups(line)
}

lap_only_groups := {trim_space(g) | some g in split(object.get(manifest_env, "LAP_ONLY_GROUPS", ""), ","); trim_space(g) != ""}

violation contains {
	"rule": "job run other",
	"verdict": "step run unseen",
	"subjects": [{"artifact": group}],
} if {
	governed
	some group in graph_groups
	group in table_groups
	not group in ci_groups
	not group in lap_only_groups
}

# --- the legs of a task, not only its name (CLOUD-2789) -----------------------
#
# A NAME MATCH CANNOT SEE A MISSING LEG. `darwin-link` runs in CI as a matrix,
# one leg per Darwin triple, and `verify` named it bare: the property above was
# satisfied while only the task's default triple linked locally, so the Intel
# leg went red in CI where no local gate looked. A leg here is a `matrix.target`
# value a judged job hands to a task whose `usage` declares it, which is how a
# task takes a triple; the clause asks that `verify` reach that leg — by name
# with the leg, or bare where the task's own body names it.
ci_task_leg contains [path, task, leg] if {
	some path, _ in workflow
	some name, job in workflow[path].jobs
	judged_job(path, name)
	some leg in matrix_targets(job)
	some step in job.steps
	contains(json.marshal(step), "matrix.target")
	some fragment in regex.find_n(data.batten.patterns["mise-run-task"], step.run, -1)
	task = split(fragment, " ")[2]
	contains(object.get(input.tree.documents["mise.toml"].tasks, [task, "usage"], ""), leg)
}

leg_reached(task, leg) if contains(verify_text, sprintf("%s %s", [task, leg]))

leg_reached(task, leg) if {
	contains(verify_text, task)
	some line in invocations(task)
	contains(line, leg)
}

# A matrix's legs in either shape GitHub takes: a `target` list, or `include:`
# entries each naming one (`dist.yml`'s shape), read alike.
matrix_targets(job) := {leg |
	some leg in object.get(job, ["strategy", "matrix", "target"], [])
	is_string(leg)
} | {leg |
	some entry in object.get(job, ["strategy", "matrix", "include"], [])
	leg := object.get(entry, "target", null)
	is_string(leg)
}

# THE TASK'S OWN COMMANDS, NOT WHAT IT DELEGATES: a body line with its template
# tags dropped, unless it is a `mise run` of another task. `darwin-link`'s
# `target-ensure x86_64-apple-darwin` installs a triple and links nothing, so a
# triple named only there is a leg the bare run never links (the independent
# review's reproduction: an aarch64-only body passed).
invocations(task) := {line |
	some raw in split(task_run(task), "\n")
	line := trim_space(concat("", regex.split(data.batten.patterns["mise-template-tag"], raw)))
	line != ""
	not startswith(line, "mise run ")
}

violation contains {
	"rule": "job run other",
	"verdict": "task run missing",
	"subjects": [{"path": path}, {"artifact": sprintf("%s %s", [task, leg])}],
} if {
	governed
	some [path, task, leg] in ci_task_leg
	not leg_reached(task, leg)
}

# --- a task an hk step runs, where verify runs the hooks ----------------------
#
# `batten-check` is the case, and until CLOUD-843 made `verify` an argv sequence
# it passed the name search above only because a COMMENT inside the old shell body
# spelled it. What actually runs it locally is hk: `hk.pkl` declares a step whose
# `check` is `mise run batten-check`, and `verify` reaches `hooks` (`hk check
# --all`) through `ci`'s `depends`. So the manifest is asked the question the
# comment was standing in for, on `covered_by_a_lane_verify_runs`'s terms: ONE
# declared link, read from hk's own file rather than a walk of the task graph.
#
# CODE LINES ONLY, for the header's reason: `hk.pkl` names tasks in comments to
# explain why they are ABSENT, and a gate that passes on its own documentation is
# the defect this clause replaces.
hook_lane := "hooks"

run_by_a_hook_step_verify_runs(task) if {
	lane_reaches(hook_lane)
	some line in object.get(input.tree.lines, "hk.pkl", [])
	not startswith(trim_space(line), "//")
	some fragment in regex.find_n(data.batten.patterns["mise-run-task"], line, -1)
	split(fragment, " ")[2] == task
}

# --- a task verify does not NAME may still be one verify RUNS -----------------
#
# THE PROPERTY IS "CI DISCOVERS NOTHING A FREE LOCAL RUN WOULD HAVE CAUGHT", and
# the name search above is a PROXY for it. The proxy is wrong in one direction
# that costs real time: two lanes where one is the other with a filter applied.
# CI selects between them (`ci.yml`, on `steps.slow.outputs.needed`); a local
# `verify` that named both would run every step of the narrow lane twice, once on
# its own and once inside the wide one, and the wide lane is this repository's
# single most expensive gate. So the manifest is asked the question the proxy was
# standing in for: is there a lane verify runs of which this one is a subset.
#
# THE RELATION IS OVER TWO DECLARED BODIES, NEVER A WALK OF THE GRAPH. The header
# refuses a reader that follows `mise run` transitively — "a second authority on
# the task graph mise owns" — and that refusal stands here. Nothing below resolves
# a task or expands a dependency chain: it reads two `run` strings that mise has
# already written down and compares them. A shape this cannot see leaves the
# relation FALSE and the original clause fires, which is the direction a miss must
# fail in.
#
# THE PAIRS ARE DATA AND SMALL ON PURPOSE, like `maintained_ecosystems` above and
# for the same reason: a claim of coverage cannot be detected as absent against an
# open world, so the claim is stated and then CHECKED. The pair is not the gate —
# it says which coverage this repository asserts, and `covering_holds` is what
# makes the assertion earn itself against the bodies as they are today.
#
# `ci:quick` is `hk check --all --profile '!slow'`; `hooks`, which `ci` depends on
# and `verify:gated` names, is `hk check --all`. Every step the profile selects,
# the unfiltered run selects too.
covering_lane := {"ci:quick": "hooks"}

task_run(name) := body_text(object.get(input.tree.documents["mise.toml"].tasks, [name, "run"], ""))

# A BODY IS A STRING OR A SEQUENCE OF STRINGS (CLOUD-843). mise runs a `run`
# array entry by entry, and `verify`, `verify:gated` and `test:musl` became
# arrays when their shell retired — so every reader above asks the entries,
# joined, where a scalar-only read would make each of those bodies undefined and
# every relation over them silently false.
body_text(run) := run if is_string(run)

body_text(run) := text if {
	is_array(run)
	text := concat("\n", [entry | some entry in run; is_string(entry)])
}

# NARROWING IS A PREFIX, AND THE DIRECTION IS THE WHOLE SOUNDNESS OF IT. `covered`
# holds when the COVERING body is a prefix of the covered one — the covered lane
# invokes the same program, in the same words, and then adds arguments. The
# reverse reading would admit a body that merely starts the same way and then
# does something else entirely.
#
# PREFIX IS NECESSARY AND NOT SUFFICIENT, and this comment is where that is
# admitted rather than glossed. An appended argument usually narrows and sometimes
# WIDENS — `--all-features` is the standing counter-example — so the prefix alone
# does not prove containment for an arbitrary pair. What makes it decisive HERE is
# that the pair is declared: a human states the two lanes stand in this relation
# and gives the reason, and this predicate is the sensor that the bodies still
# bear it out. Adding a pair is a judgement; keeping one is mechanised. Do not
# generalise this into an undeclared prefix rule over every task — that would
# silently admit the widening case.
covering_holds(task, covering) if {
	narrowed = task_run(task)
	full = task_run(covering)
	narrowed != ""
	full != ""
	startswith(narrowed, full)
	narrowed != full
}

# `verify` reaches a lane it NAMES, or one named in the `depends` of a task it
# names. Exactly one level, which is the depth this tree has
# (`verify:gated` -> `ci` -> `hooks`); a third link leaves this undefined and the
# parity clause fires, rather than this quietly following the graph.
lane_reaches(lane) if contains(verify_text, lane)

lane_reaches(lane) if {
	some name, task in input.tree.documents["mise.toml"].tasks
	contains(verify_text, name)
	lane in object.get(task, "depends", [])
}

covered_by_a_lane_verify_runs(task) if {
	covering = covering_lane[task]
	covering_holds(task, covering)
	lane_reaches(covering)
}

# AND THE DUPLICATION ITSELF, which is the mechanism this relation SHIPS WITH
# rather than the judgement it replaces. Permitting a narrowed lane to go unnamed
# is only half the change; the other half is that naming BOTH is now a defect, and
# nothing above notices it. A `depends` list carrying a lane and the lane that
# covers it runs every step of the narrow one twice per lap — which is the cost
# the relation exists to let this repository stop paying, and it would come
# straight back the next time someone adds `ci:quick` to the list "to be sure".
#
# THE SUBJECT IS THE DEPENDS LIST, NOT THE PAIR. The pair is sound in both these
# trees; what is wrong is a caller electing to run both members of it. So this
# reads the one place that election is made.
depends_of(name) := object.get(input.tree.documents["mise.toml"].tasks, [name, "depends"], [])

# The covering lane may be named DIRECTLY in the list, or reached through one it
# names — `ci:quick` beside `ci` is the shape this repository actually had, and a
# rule that only caught `ci:quick` beside `hooks` would have missed it entirely.
names_the_covering_lane(list, covering) if covering in list

names_the_covering_lane(list, covering) if {
	some named in list
	covering in depends_of(named)
}

violation contains {
	"rule": "job run other",
	"verdict": "task run duplicate",
	"subjects": [{"path": "mise.toml"}, {"artifact": task}],
} if {
	governed
	some task, covering in covering_lane
	some caller in ["verify", "verify:gated"]
	list = depends_of(caller)
	task in list
	names_the_covering_lane(list, covering)
}

# ANTI-VACUITY, and it is the half that keeps the data above from becoming a
# permanent exemption. A declared pair whose bodies no longer stand in the
# relation is a task exempted from parity for a reason that has stopped being
# true — which is exactly the silent hole the pair was allowed in order to avoid.
# It fires on a retired task, a renamed one, and a `ci:quick` respelled to
# something `hooks` does not subsume.
violation contains {
	"rule": "job run other",
	"verdict": "task cover stale",
	"subjects": [{"path": "mise.toml"}, {"artifact": task}],
} if {
	governed
	some task, covering in covering_lane
	not covering_holds(task, covering)
}

# --- a lane verify CANNOT run locally, approximated by one it can (CLOUD-1840) --
#
# A SECOND RELATION RATHER THAN A WIDENING OF THE FIRST, because it answers a
# different question about the same premise. `covering_lane` above is about
# CONTAINMENT: one body is the other with a filter applied, so running the wide
# one runs every step of the narrow one and naming both is waste. Nothing about
# that shape fits here, which is why reusing it was tried and refused — see the
# prefix rule's own warning against generalising it.
#
# THE PREMISE IS THE ONE STATED AT property 3's HEAD: "a free local run would
# have caught it". The foreign-runner exemption exists because that premise is
# FALSE on an OS the author is not — there is no local Windows. This relation
# exists because the premise can fail a second way: the run is not free. Measured
# 2026-09-19 on a quiet 4-core container, each suite alone with nothing else
# running: `test:cargo` 256.4s against `test:musl` 2261.6s over the same 5570
# cases, 8.8x, with parallel efficiency 3.83 against 3.87 — so the cost is the
# TARGET rather than contention, and it lands inside the gate a branch must clear
# before it may ask for the landing lease. A lane that costs nine times the suite
# beside it is not a free local run, and property 3's premise does not reach it.
#
# WHAT THIS IS NOT. It is not a route to dropping the check: arm three below
# requires the exempted task to still be run by a `pull_request` job, so the
# exemption moves a lane OFF the local gate and nowhere else. `musl` stays in
# `CI_REQUIRED_CHECKS`, stays on `pull_request`, and the task stays declared and
# runnable by name. The same reasoning is why `windows` and `macos` keep their
# jobs while taking the runner exemption.
#
# THE CLAIM IS STATED AND THEN CHECKED, exactly as `covering_lane` is and for the
# same reason (see its own paragraph): a claim of coverage cannot be detected as
# absent against an open world. Here the claim is that `cross-check` approximates
# `test:musl`, and `over` names WHAT makes the approximation true — the triple
# both bodies must still mention. `cross-check` type-checks
# `x86_64-unknown-linux-musl` and `test:musl` executes against it; a type-check
# cannot see a behavioural fault, which is the coverage CI keeps, and it CAN see
# the target still building, which is what makes it an approximation rather than
# nothing. If `cross-check` stops naming the triple the claim stops holding and
# property 3 re-arms on `test:musl`, which is the direction a miss must fail in.
approximated_lane := {"test:musl": {"by": "cross-check", "over": "x86_64-unknown-linux-musl"}}

# BOTH bodies, never one. Reading only the approximator would let a `test:musl`
# retargeted at a different triple keep an exemption earned by this one; reading
# only the exempted task would let `cross-check` drop the triple silently.
approximation_holds(task, entry) if {
	contains(task_run(task), entry.over)
	contains(task_run(entry.by), entry.over)
}

approximated_task_runs_in_ci(task) if {
	some [_, used] in ci_task_used
	used == task
}

# THE CI ARM IS DELIBERATELY ABSENT HERE and present only in the staleness clause
# below. This predicate is consulted from the parity violation, which has already
# bound `task` out of `ci_task_used` — so a conjunct asserting the task runs in CI
# is true by construction at this call site, and a mutation over it would SURVIVE
# for a reason that has nothing to do with the gate. `rules/policy-modules.md`
# names that trap: choose a mutation that discriminates.
approximated_by_a_lane_verify_runs(task) if {
	entry = approximated_lane[task]
	approximation_holds(task, entry)
	lane_reaches(entry.by)
}

# ANTI-VACUITY, three ways a declared approximation stops being true. Same role as
# `task cover stale` one clause up: the data above is allowed to exempt a lane
# only for as long as the reason it was allowed still holds.
violation contains {
	"rule": "job run other",
	"verdict": "task admit stale",
	"subjects": [{"path": "mise.toml"}, {"artifact": task}],
} if {
	governed
	some task, entry in approximated_lane
	not approximation_holds(task, entry)
}

violation contains {
	"rule": "job run other",
	"verdict": "task admit stale",
	"subjects": [{"path": "mise.toml"}, {"artifact": task}],
} if {
	governed
	some task, entry in approximated_lane
	not lane_reaches(entry.by)
}

# The arm that keeps this from becoming a deletion route: a lane exempted from the
# LOCAL gate must still be run by a pull-request job somewhere, or the declaration
# is exempting a task nothing checks at all.
violation contains {
	"rule": "job run other",
	"verdict": "task admit stale",
	"subjects": [{"path": "mise.toml"}, {"artifact": task}],
} if {
	governed
	some task, _ in approximated_lane
	not approximated_task_runs_in_ci(task)
}

# --- the required roster names exactly the pull-request jobs (property 5) -----
#
# Both directions, and each is a different false green. A job added and not
# listed is silently unrequired, which is the shape CLOUD-327 records; a listed
# name matching no job waits forever for a run nothing will ever create.

roster_names contains base_name(trim_space(part)) if {
	some part in split(manifest_env.CI_REQUIRED_CHECKS, ",")
	trim_space(part) != ""
}

job_display_names contains base_name(name) if {
	some path, _ in workflow
	on_pull_request(path)
	not spend_authorised(path)
	some key, job in workflow[path].jobs
	not calls(path, key)
	name := object.get(job, "name", key)
}

# A CALLING JOB CREATES ITS CALLEE'S CHECKS, NOT ONE OF ITS OWN (CLOUD-2554):
# GitHub names each `<caller> / <callee job>`, so that is the name the roster must
# carry and the one compared here.
job_display_names contains base_name(sprintf("%s / %s", [caller, called])) if {
	some path, _ in workflow
	on_pull_request(path)
	some key, job in workflow[path].jobs
	callee = calls(path, key)
	caller := object.get(job, "name", key)
	some ckey, cjob in workflow[callee].jobs
	called := object.get(cjob, "name", ckey)
}

# THE DECLARED RETIRING SET (CLOUD-2301). `fast-forward.yml` judges a head
# against TRUNK's roster, so a job leaves in two steps: off the roster while it
# still answers, then deleted. The first step is a pull-request job missing from
# the roster, which the arm below refuses — so the name moves to
# `CI_RETIRING_CHECKS`, where it is excused from that arm and from nothing else.
# Unset reads as empty: the set is a transition, not a standing declaration.
retiring_names contains base_name(trim_space(part)) if {
	some part in split(object.get(manifest_env, "CI_RETIRING_CHECKS", ""), ",")
	trim_space(part) != ""
}

job_in_roster(name) if name in roster_names

job_in_roster(name) if name in retiring_names

roster_name_has_a_job(name) if name in job_display_names

# THE SET MUST NOT BECOME A HOLE, two ways. A retiring name still on the roster
# is a job both required and excused, so the excuse is a second authority over
# the same name. A retiring name no pull-request job creates is a step two that
# deleted the job and kept the declaration, which then excuses whatever job is
# next given that name.
violation contains {
	"rule": "check list other",
	"verdict": "check list duplicate",
	"subjects": [{"path": "mise.toml"}, {"artifact": name}],
} if {
	governed
	some name in retiring_names
	name in roster_names
}

violation contains {
	"rule": "check list other",
	"verdict": "check name stale",
	"subjects": [{"path": "mise.toml"}, {"artifact": name}],
} if {
	governed
	some name in retiring_names
	not roster_name_has_a_job(name)
}

violation contains {
	"rule": "check list other",
	"verdict": "check name unknown",
	"subjects": [{"path": "mise.toml"}, {"artifact": name}],
} if {
	governed
	some name in roster_names
	not roster_name_has_a_job(name)
}

violation contains {
	"rule": "check list other",
	"verdict": "job list missing",
	"subjects": [{"path": "mise.toml"}, {"artifact": name}],
} if {
	governed
	some name in job_display_names
	not job_in_roster(name)
}

# --- the release PR opens as a draft (property 4) -----------------------------
#
# release-plz rewrites its branch on every push to the trunk, and a non-draft
# pull request turns each of those refreshes into a full matrix on a diff that is
# a version bump and a changelog entry — measured at 5 of 30 runs in one
# 37-minute window, four of them thrown away by the next refresh. `pr_draft` is
# the whole mechanism, so it is the thing to sense.

release_config := input.tree.documents["release-plz.toml"]

violation contains {
	"rule": "release open early",
	"verdict": "release open early",
	"subjects": [{"path": "release-plz.toml"}],
} if {
	governed
	release_config
	object.get(release_config, ["pr", "pr_draft"], false) != true
	object.get(release_config, ["pr_draft"], false) != true

	# `[workspace]` IS WHERE release-plz ACTUALLY READS IT, and its absence here
	# was a false positive this clause could not report because the module was
	# silent (measured 2026-09-04, found by repairing the `manifest` binding
	# above). This repository sets `pr_draft = true` under `[workspace]`, which is
	# the documented home for a workspace-wide default; the two spellings above
	# are the top-level and `[pr]` forms, and neither is what release-plz reads
	# for a workspace. All three are checked because a consumer may set it at any
	# of them and the mechanism is satisfied by any one.
	object.get(release_config, ["workspace", "pr_draft"], false) != true
}

# --- one bot serves every ecosystem this tree maintains (properties 12-14) ----

renovate := input.tree.documents["renovate.json5"]

# 12, INVERTED. The file is gone and must stay gone; a re-added `dependabot.yml`
# puts a second bot back on ecosystems the first already owns, and nothing else
# in this tree would go red about it. Read from `tracked` because the predicate
# is about a path EXISTING, which a parsed document cannot answer — an absent
# document and an unparseable one look the same there.
dependabot_absent if not ".github/dependabot.yml" in input.tree.tracked

violation contains {
	"rule": "bound cover partial",
	"verdict": "config carry duplicate",
	"subjects": [{"path": ".github/dependabot.yml"}],
} if {
	governed
	not dependabot_absent
}

# 13. THE FIVE KEYS THAT DECIDE WHAT THE LANE SPENDS AND WHAT IT COVERS. Each is
# matched with its VALUE, because a key set to anything but the fix is the same
# defect as the key absent. `prConcurrentLimit` is where that bites hardest:
# Renovate reads `0` as UNLIMITED, so the bound and its own negation differ by a
# single character.
renovate_key_ok("draftPR") if renovate.draftPR == true

renovate_key_ok("rebaseWhen") if renovate.rebaseWhen == "behind-base-branch"

renovate_key_ok("prConcurrentLimit") if renovate.prConcurrentLimit > 0

renovate_key_ok("minimumReleaseAge") if count(renovate.minimumReleaseAge) > 0

renovate_key_ok("vulnerabilityAlerts") if is_object(renovate.vulnerabilityAlerts)

violation contains {
	"rule": "bound cover partial",
	"verdict": "bound declare missing",
	"subjects": [{"path": "renovate.json5"}, {"artifact": key}],
} if {
	governed
	renovate
	some key in ["draftPR", "rebaseWhen", "prConcurrentLimit", "minimumReleaseAge", "vulnerabilityAlerts"]
	not renovate_key_ok(key)
}

# THE FIFTH KEY, ASSERTED WHERE IT MUST BE WRITTEN rather than merely present.
# A top-level `semanticCommitType` is exactly where it DOES NOT WORK:
# `config:recommended` expands to include a catch-all
# `{ matchPackageNames: ["*"], semanticCommitType: "chore" }`, and `packageRules`
# outrank top-level config. Measured on the lane's first run — every subject
# `chore(deps)` while the config said `ci`, with every other key demonstrably in
# effect. So the property asks for it inside `packageRules`, which are appended
# after the preset's and win.
commit_type_is_scoped if {
	some rule in renovate.packageRules
	count(rule.semanticCommitType) > 0
}

violation contains {
	"rule": "bound cover partial",
	"verdict": "commit name unnamed",
	"subjects": [{"path": "renovate.json5"}],
} if {
	governed
	renovate
	not commit_type_is_scoped
}

# 14. THE SET IS DATA AND SMALL ON PURPOSE. It names the ecosystems this
# repository actually maintains, so an absence is answerable at all — absence
# cannot be detected against an open world. An ecosystem nobody updates goes
# stale with nothing red anywhere, which is how one pinned toolchain sat twelve
# releases behind under a green weekly currency check.
maintained_ecosystems := ["cargo", "github-actions", "mise"]

violation contains {
	"rule": "bound cover partial",
	"verdict": "manifest cover missing",
	"subjects": [{"path": "renovate.json5"}, {"artifact": eco}],
} if {
	governed
	renovate
	some eco in maintained_ecosystems
	not eco in renovate.enabledManagers
}

# --- the fan-in is named, and the abandon spares it (property 17) -------------
#
# A red required check cancels the runs still spending on that commit. That
# saving has exactly one way to become a disaster: cancelling the run that
# carries the fan-in, which is the single context branch protection requires, so
# a cancelled one is a head that can never grade and never land.
#
# The exclusion is data, and data goes stale silently. Four assertions, and the
# last is the anti-vacuity term: the declared check is in the required roster,
# the declared workflow declares a job of that name, the abandon reads the
# declaration rather than a literal, and the lander actually calls it.

fanin_check := manifest_env.CI_FANIN_CHECK

fanin_workflow := manifest_env.CI_FANIN_WORKFLOW

violation contains {
	"rule": "job wire missing",
	"verdict": "job require missing",
	"subjects": [{"path": "mise.toml"}, {"artifact": fanin_check}],
} if {
	governed
	not base_name(fanin_check) in roster_names
}

violation contains {
	"rule": "job wire missing",
	"verdict": "workflow declare empty",
	"subjects": [{"path": fanin_workflow}, {"artifact": fanin_check}],
} if {
	governed
	not fanin_job_declared
}

fanin_job_declared if {
	some key, job in workflow[fanin_workflow].jobs
	base_name(object.get(job, "name", key)) == base_name(fanin_check)
}

# THE FAN-IN CAN NEVER BE SKIPPED (CLOUD-2317). It is the one context branch
# protection requires, and the host counts a job skipped by its own `if:` as
# SUCCESS. So its condition is `always()` and nothing else: a draft term made
# every draft push write a passing `final` (d11b89f reached `main` on one with no
# CI run), and NO condition at all skips it whenever a needed job fails, which is
# the same false green by another road. Exact rather than "contains always()",
# because any conjunct added beside it is a new way to reach a skip.
fanin_if_always(job) if trim_space(object.get(job, "if", "")) in {"${{ always() }}", "always()"}

violation contains {
	"rule": "job wire missing",
	"verdict": "job skip loose",
	"subjects": [{"path": fanin_workflow}, {"artifact": fanin_check}],
} if {
	governed
	some key, job in workflow[fanin_workflow].jobs
	base_name(object.get(job, "name", key)) == base_name(fanin_check)
	not fanin_if_always(job)
}

# THE DECLARATION IS READ, NOT RESTATED. A literal path in the abandon site would
# be a second authority for one fact, and the one that drifts is always the copy
# nobody edits.
#
# REPOINTED AT THE ENGINE (CLOUD-1148), AND THE DELETION DOES NOT SILENCE THIS.
# The subject was `mise-tasks/abandon-matrix.sh`, read as LINES because a shell
# program has no parser here. Retiring it does not make these two rules go
# quiet — `input.tree.lines[<gone>]` is undefined, so both helpers go FALSE and
# both violations FIRE. A retirement that only deleted the files would have
# reported two findings naming paths that no longer exist, which is why the
# repoint lands in the same change.
#
# `crates/batten/src/lib.rs` is read as lines for the same reason its predecessor
# was: this asks whether one identifier appears at the site, which is a text
# question rather than a structural one, and building a Rust document for it
# would be a parser this module does not need.
#
# AND THE IDENTIFIER IS THE ENGINE'S OWN. `CI_FANIN_WORKFLOW` is what the
# compensation reads — the workflow PATH a run carries, which is what
# `land::worthless` compares against. Its sibling `CI_FANIN_CHECK` is a check
# NAME and belongs to `checks_green::Roster`; the engine read the wrong one of
# the two for the whole of this branch, so `spared` was always 0 and the fan-in's
# own run was cancelled with the rest. Naming the variable here rather than the
# task is what makes that a finding next time.
#
# AND THE READ MUST SIT AT THE CONSTRUCTOR, WHICH IS THE HALF THIS RULE WAS
# MISSING (review of #848). Asking "does this file mention `CI_FANIN_WORKFLOW`"
# and "does this file call `land::abandon`" as two INDEPENDENT questions over
# ~6,000 lines is satisfied by an unrelated read plus a call handed the check
# name — which is the exact defect the paragraph above records as having been
# live for the whole of this branch, so the rule could not have caught its own
# subject.
#
# The join is `land::FanIn::from_workflow_path`, whose argument is the
# declaration, within a THREE-LINE window because rustfmt splits the call. The
# window is deliberately not one line: pinning the formatter's current output
# would make a reflow silence the gate, which is the dead-gate class
# `.claude/rules/policy-modules.md` warns about one level up. `land::FanIn` is
# the other half and it is the COMPILER's — a check name no longer type-checks
# in that argument position at all, so the two mechanisms hold the same join
# from opposite ends.
abandon_reads_declaration if {
	lines = input.tree.lines["crates/batten/src/lib.rs"]
	some i, j
	contains(lines[i], "FanIn::from_workflow_path")
	j >= i
	j <= i + 2
	contains(lines[j], "CI_FANIN_WORKFLOW")
}

violation contains {
	"rule": "job wire missing",
	"verdict": "job declare duplicate",
	"subjects": [{"path": "crates/batten/src/lib.rs"}],
} if {
	governed
	fanin_workflow
	not abandon_reads_declaration
}

# ANTI-VACUITY. Every assertion above is about making the abandon SAFE; none of
# them notices that it is never called. A mechanism nothing invokes passes each
# of them and saves nothing.
#
# The predecessor asked whether `mise-tasks/land.sh` named `abandon-matrix`. The
# successor's equivalent is whether the lap's compensation dispatch reaches
# `land::abandon` at all — the same question about the same wiring, one layer
# down, and still the only one of these rules that notices a dead mechanism.
lander_calls_abandon if {
	some line in input.tree.lines["crates/batten/src/lib.rs"]
	contains(line, "land::abandon")
}

violation contains {
	"rule": "job wire missing",
	"verdict": "job reach dead",
	"subjects": [{"path": "crates/batten/src/lib.rs"}],
} if {
	governed
	fanin_workflow
	not lander_calls_abandon
}

# --- an unauthorised run is stopped before it spends (header property 7) -----
#
# The landing lease serialises landing, but it was enforced entirely inside the
# lander — so anything else pushing to a ready pull request bought a full matrix
# without ever touching the lock. Measured: four concurrent matrices while the
# lease changed hands three times, every holder honouring it.
#
# The remedy is a FIRST step in every job that can start immediately, and this is
# the sensor that no job is added without it. A job that installs a toolchain and
# then asks permission has already spent most of what asking was meant to save.
#
# Jobs with `needs:` are exempt for a REASON rather than by enumeration: a fan-in
# cannot start before its dependencies are terminal, so it can never spend a
# runner ahead of the cancellation.

lease_step_name := "Landing lease precondition"

starts_with_the_lease(path, name) if {
	workflow[path].jobs[name].steps[0].name == lease_step_name
}

# A CALLING JOB SPENDS THROUGH ITS CALLEE (CLOUD-2554), so the lease must open
# every job the called workflow runs; a caller has no steps of its own to carry it.
starts_with_the_lease(path, name) if {
	callee = calls(path, name)
	count(workflow[callee].jobs) > 0
	every _, job in workflow[callee].jobs {
		job.steps[0].name == lease_step_name
	}
}

violation contains {
	"rule": "lease ask missing",
	"verdict": "lease guard absent",
	"subjects": [{"path": path}, {"artifact": name}],
} if {
	governed
	some path, _ in workflow
	on_pull_request(path)
	some name, job in workflow[path].jobs
	not job.needs
	not starts_with_the_lease(path, name)
	not spend_authorised(path)
}

# AND THE STEP MUST BE ALLOWED TO FAIL. The clause above matches the step's NAME,
# so a copy that reds its own job reads as present and correct. The precondition
# never exits non-zero by its own contract — but that promise is made by the
# fetched program, and the CALLER is what decides whether a body that will not
# PARSE is fatal. A truncated response or a bad edit makes the shell a syntax
# error in the FIRST step of every job: the step reds, the fan-in fails its
# dependencies, and the lander re-drafts on red — so one bad response re-drafts
# the whole fleet through the mechanism built to protect it.
#
# COUNTED rather than grepped for absence, because the two forms differ only by a
# suffix and a search for the bare spelling would pass a file carrying both.
# THE COUNTED SPELLING MOVED WITH THE STEP (CLOUD-1148). It was
# `bash -c "$body"`, the fetched-script invocation — and when that step became
# `batten lease guard`, both comprehensions counted a string no workflow
# contains. Zero invocations means the clause below cannot fire, so the predicate
# would have gone DEAD WHILE LOADING CLEAN, which is the class this repository
# exists to refuse and the reason these two move in the same change as the YAML.
#
# What is counted is unchanged in kind: the guard's own invocation, and the same
# invocation carrying its tolerance. The property is still "every invocation
# carries its `|| exit 0`", because the harm is still the one the clause below
# names — a step that reds makes the RUN `failure` rather than `cancelled`,
# `final` fails its `needs:` under `!cancelled()`, and the lander re-drafts the
# fleet.
#
# COUNTED rather than grepped for absence, for the reason the predecessor gave:
# the two forms differ only by a suffix, so a search for the bare spelling would
# pass a file carrying both.
# PAIRED PER INVOCATION, NEVER TWO INDEPENDENT TOTALS. These were two `count`s
# compared for equality, and equal totals is not the property: a file with two
# invocations, one of them untolerated, passes as soon as any unrelated line
# anywhere in it carries the tolerance string. The comparison could be satisfied
# by a coincidence, over the one clause whose failure re-drafts the whole fleet.
#
# The invocation is a two-line spelling — the guard's argv ends in a `\` and its
# operands and `|| exit 0` follow on the next line — so the tolerance belongs to
# the line immediately AFTER the one that invokes. Indexing is what expresses
# that; counting cannot.
lease_invocations(path) := count([i |
	some i, line in input.tree.lines[path]
	contains(line, "lease guard \\")
])

# An invocation whose CONTINUATION does not carry the tolerance. An absent next
# line reads as untolerated, which is the direction a miss must fail in: a guard
# invocation at end-of-file has no `|| exit 0` at all.
lease_untolerated(path) := count([i |
	some i, line in input.tree.lines[path]
	contains(line, "lease guard \\")
	not tolerated_at(path, i)
])

tolerated_at(path, i) if {
	contains(input.tree.lines[path][i + 1], "\"$LEASE_RUN_ID\" || exit 0")
}

violation contains {
	"rule": "lease ask missing",
	"verdict": "lease guard unsafe",
	"subjects": [{"path": path}],
} if {
	governed
	some path, _ in input.tree.lines
	lease_invocations(path) > 0
	lease_untolerated(path) > 0
}

# --- a workflow reading check status decides green through one predicate ------
#
# The green predicate has one home, and every hand-rolled copy of it so far has
# been the same defect: filtering out skipped runs counts a wholly skipped set as
# zero outstanding, i.e. green, which is exactly what a draft-era refresh looks
# like. Keyed to the check-runs ENDPOINT rather than to a banned spelling,
# because the spelling is what a rewrite changes and the fetch is what it cannot
# avoid.

reads_check_runs(path) if {
	some _, job in workflow[path].jobs
	some step in job.steps
	contains(object.get(step, "run", ""), "check-runs")
}

decides_through_checks_green(path) if {
	some _, job in workflow[path].jobs
	some step in job.steps
	contains(object.get(step, "run", ""), "checks-green")
}

violation contains {
	"rule": "check grade twice",
	"verdict": "check grade twice",
	"subjects": [{"path": path}],
} if {
	governed
	some path, _ in workflow
	reads_check_runs(path)
	not decides_through_checks_green(path)
}

# --- every branch a bot lands on has a watcher at the trigger ----------------
#
# A bot's pull requests are not landed by an agent: nothing runs on the bot's
# behalf unless a workflow is watching its heads. Handing an ecosystem to a bot
# without also pointing a lander at that bot's branch prefix is a complete,
# silent failure — the lane proposes, the pull requests accumulate, and no check
# anywhere is red about it. Measured twice, the second reproducing 84 seconds
# after the first was hand-landed.
#
# AT THE TRIGGER, NEVER A JOB CONDITION, which is the `workflow_run` finding
# reused rather than restated: a condition is evaluated after the run exists, so
# a lander scoped only there is not scoped.
#
# THE PREFIXES ARE READ FROM THE CONFIG THAT OWNS EACH LANE rather than assumed,
# and a lane whose config is absent is not asked for a watcher — no release
# config means no release pull requests to land.

bot_prefix("renovate.json5") := object.get(renovate, "branchPrefix", "renovate/")

bot_prefix("release-plz.toml") := object.get(release_config, ["pr", "pr_branch_prefix"], "release-plz-")

lane_is_live("renovate.json5") if renovate

lane_is_live("release-plz.toml") if release_config

watched(prefix) if {
	some path, _ in workflow
	some _, trigger in triggers(path)
	some branch in trigger.branches
	startswith(branch, prefix)
}

violation contains {
	"rule": "branch watch missing",
	"verdict": "branch watch missing",
	"subjects": [{"path": config}, {"artifact": bot_prefix(config)}],
} if {
	governed
	some config in ["renovate.json5", "release-plz.toml"]
	lane_is_live(config)
	not watched(bot_prefix(config))
}

# --- a cached path holds still across a rebase (CLOUD-1342) -------------------
#
# `actions/cache` identifies an entry by key AND VERSION, and it defines version
# as "a hash generated for a combination of compression tool used … and the
# `path` of directories being cached". So a `path` carrying a workflow EXPRESSION
# is a path that can differ between two runs of the same job — and when it does,
# the entry the first run saved is unreachable to the second whatever its key
# says. The miss is total and it is silent: the step reports `Cache not found`
# and the job simply does the work again.
#
# MEASURED, AND THE FIRST DIAGNOSIS BLAMED THE WRONG HALF. The `perf` job cached
# `target/perf/base-<merge base>`, interpolated; `land` rebases every lap, so the
# merge base moved on every lap and the entry's identity moved with it — 4 runs
# across 2 pull requests, ZERO hits, ~190 MB written and discarded each time. The
# remedy first written down was to drop the SHA from the KEY, which would have
# changed nothing whatever, because the path had already put the entry out of
# reach. That wrong turn is why this is a predicate and not a comment: the defect
# costs a full build every run, is invisible in the job log, and reads exactly
# like a cache that has not been populated yet.
#
# THE KEY IS DELIBERATELY NOT JUDGED. An expression BELONGS in a key — telling
# one entry from another is what a key is FOR — so a rule over both halves would
# refuse the one shape that works. An earlier draft of this paragraph justified
# that with "a key that never moves never SAVES", which is true of the action in
# general and is NOT the reason here: this repository's own `perf` job now
# restores and never saves, so its key carries no expression at all and is
# correct. The path is the half that has to hold still; that is the whole claim.
#
# ALL THREE SPELLINGS ARE THE SAME ACTION. `actions/cache/restore` and
# `actions/cache/save` derive an entry's version from `path` exactly as the
# composite `actions/cache` does, so an interpolated path is the identical silent
# total miss. Matching only the composite spelling would have left this predicate
# live and reaching nothing the moment a job split restore from save — which is
# precisely what CLOUD-1342 does.

cache_action(step) if cache_uses(object.get(step, "uses", ""))

cache_uses(uses) if startswith(uses, "actions/cache@")

cache_uses(uses) if startswith(uses, "actions/cache/")

path_varies_between_runs(step) if contains(object.get(step, ["with", "path"], ""), "${{")

violation contains {
	"rule": "path reach dead",
	"verdict": "path reach dead",
	"subjects": [{"path": path}, {"artifact": name}],
} if {
	governed
	some path, _ in workflow
	some name, job in workflow[path].jobs
	some step in job.steps
	cache_action(step)
	path_varies_between_runs(step)
}

# --- a release leg provisions what it needs, not everything (CLOUD-1786) ------
#
# "INSTALLS EVERYTHING" IS THE PROPERTY THAT COST A PLATFORM BINARY. Unset,
# `mise-action` installs every `[tools]` entry, so a release leg's success
# depends on every pinned tool resolving — including ones with no part in
# building a binary. Measured on v0.0.160: the aarch64-unknown-linux-gnu leg died
# resolving `zizmor`, a GitHub Actions linter, against Sigstore's TUF CDN before
# compilation started, and the release shipped without that architecture.
# `renovate` and its 611 npm packages sit on the same path.
#
# PRESENCE, NOT MEMBERSHIP, and the narrowness is deliberate. Asserting WHICH
# tools the list must name would make this a second authority on what a release
# build needs, which is `mise.toml`'s and `batten dist`'s to answer — the same
# objection `ci-parity`'s own header raises against re-deriving the task graph
# here. `ci-tools-check` already holds the other direction, that every name in a
# list resolves to a `[tools]` entry. What has no gate is the list existing at
# all, and that is the half whose absence is silent.
#
# THE JOB IS DERIVED, NEVER NAMED, for `bats-invocation`'s measured reason: a
# clause naming `jobs.dist` would keep asserting about a job that no longer
# builds the release the moment the work moved, staying green over the one that
# does. So the subject is whichever job runs the dist task, and it follows it.
#
# `install_args` is read as non-empty rather than merely present: an empty string
# is what a half-finished narrowing leaves behind, and `mise-action` treats it as
# "install everything" — the exact state this refuses, wearing the shape of a
# list.

builds_a_release_artifact(job) if {
	some step in job.steps
	contains(object.get(step, "run", ""), "mise run dist")
}

provisions_from_a_list(job) if {
	some step in job.steps
	contains(object.get(step, "uses", ""), "mise-action@")
	object.get(step, ["with", "install_args"], "") != ""
}

violation contains {
	"rule": "job list loose",
	"verdict": "job list loose",
	"subjects": [{"path": path}, {"artifact": name}],
} if {
	governed
	some path, _ in workflow
	some name, job in workflow[path].jobs
	builds_a_release_artifact(job)
	not provisions_from_a_list(job)
}

# --- the release path (CLOUD-2033 G3) -----------------------------------------
#
# `main`'s pin names only a release that is published, immutable, complete and
# verified, and the WORKFLOW SHAPE is half of what keeps it so: one poster of the
# `release-path` status, one dispatcher of the build, one publisher, every writer
# of `main` serialised and frozen while a release is in flight, no workflow that
# creates or deletes a tag. Each clause below is one of those, named in the
# subject, all under one verdict: the class is "the release path's wiring is
# wrong", and which wire is the pointer.
#
# VACUOUS UNTIL THE TREE RUNS THE PATH: a tree with no `release-artifacts.yml`
# has no release path to wire, so nothing here applies to it.

release_artifacts := ".github/workflows/release-artifacts.yml"

# THE LAND IS ITS OWN WORKFLOW (CLOUD-2287): the build ends by baking
# `install.lock` onto the release head, and that bake must pass CI before the
# cut dispatches the land, so the land cannot be the build's last job.
release_land := ".github/workflows/release-land.yml"

release_path_adopted if workflow[release_artifacts]

step_text(step) := body_text(object.get(step, "run", ""))

job_steps(path, name) := object.get(workflow[path].jobs[name], "steps", [])

job_text(path, name) := concat("\n", [step_text(step) | some step in job_steps(path, name)])

# A step's body AND its environment: a one-line `ci step` hands its route and
# fields over in `env:`, so the ref a step writes is often named only there.
step_all(step) := concat("\n", array.concat([step_text(step)], [value |
	some _, value in object.get(step, "env", {})
	is_string(value)
]))

needs_of(job) := job.needs if is_array(job.needs)

needs_of(job) := [job.needs] if is_string(job.needs)

needs_of(job) := [] if not job.needs

# EACH HEAD NAMES ITS VERDICT LITERALLY, never through a helper: the engine's
# registry census reads a refusal's verdict off the `violation` head and does
# not follow a value across a rule boundary, so a helper-built object reads as
# raising nothing and the bundle does not load.

# A job writes the trunk: a ref write to `heads/main`, or the fast-forward action.
writes_main(path, name) if {
	some step in job_steps(path, name)
	contains(step_all(step), "git/refs/heads/main")
}

writes_main(path, name) if {
	some step in job_steps(path, name)
	startswith(object.get(step, "uses", ""), "sequoia-pgp/fast-forward@")
}

# The cut: a job that dispatches the build — through the verb that drafts and
# dispatches, or directly.
dispatches_build(path, name) if {
	some step in job_steps(path, name)
	contains(step_text(step), "release cut")
}

dispatches_build(path, name) if {
	some step in job_steps(path, name)
	contains(step_text(step), "gh workflow run release-artifacts.yml")
}

dispatches_build(path, name) if {
	some step in job_steps(path, name)
	contains(step_text(step), "release-artifacts.yml/dispatches")
}

# THE ONE POSTER of `release-path`: the predicate, in `ci`, in `land`, and in
# the release guard's one-time probe seeding.
release_path_poster := {
	".github/workflows/ci.yml": "batten-check",
	".github/workflows/release-land.yml": "land",
	".github/workflows/release-guard.yml": "settings",
}

posts_release_path(step) if {
	text = step_text(step)
	contains(text, "release path")
	contains(text, "--post")
}

posts_release_path(step) if {
	text = step_text(step)
	contains(text, "statuses/")
	contains(text, "release-path")
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("release-path is posted by %s", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, job in doc.jobs
	some step in object.get(job, "steps", [])
	posts_release_path(step)
	not release_path_poster[path] == name
}

# `latest` MOVES ONLY AFTER `main` DOES: in `land`, after its ref write, and in
# the release guard's `pinned` re-application.
marks_latest(step) if contains(replace(step_text(step), "--latest=false", ""), "--latest")

latest_allowed(path, name, i) if {
	path == release_land
	name == "land"
	some j, earlier in job_steps(path, name)
	contains(step_all(earlier), "git/refs/heads/main")
	j < i
}

latest_allowed(path, name, _) if {
	path == ".github/workflows/release-guard.yml"
	name == "pinned"
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s marks a release latest before main reaches it", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	some i, step in job_steps(path, name)
	marks_latest(step)
	not latest_allowed(path, name, i)
}

# EVERY WRITER OF `main` SHARES ONE GROUP, FIFO.
serialised(job) if {
	job.concurrency.group == "main-writer"
	job.concurrency["cancel-in-progress"] == false
	job.concurrency.queue == "max"
}

main_writer(path, name) if writes_main(path, name)

main_writer(path, name) if dispatches_build(path, name)

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s writes main outside main-writer", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, job in doc.jobs
	main_writer(path, name)
	not serialised(job)
}

# EVERY `--clobber` UPLOAD IS DRAFT-GUARDED: a build of one commit never fills a
# draft for another, and a published release's assets are never replaced.
guarded_before(path, name, i) if {
	some j, earlier in job_steps(path, name)
	j < i
	contains(step_text(earlier), "release guard")
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s uploads with --clobber unguarded", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	some i, step in job_steps(path, name)
	contains(step_text(step), "--clobber")
	not guarded_before(path, name, i)
}

# NO WORKFLOW CREATES OR DELETES A TAG: a `v*` tag exists only for a release —
# on a draft at most, deleted with it by `release discard`; on a published
# release, created by the publish and locked by immutability.
reads_tags_only(text) if contains(text, "--points-at")

reads_tags_only(text) if contains(text, "--list")

reads_tags_only(text) if contains(text, "--contains")

writes_a_tag(text) if contains(text, "gh release delete")

writes_a_tag(text) if {
	contains(text, "git tag ")
	not reads_tags_only(text)
}

writes_a_tag(text) if {
	contains(text, "refs/tags/")
	contains(text, "POST")
}

writes_a_tag(text) if {
	contains(text, "git push")
	contains(text, "refs/tags")
}

writes_a_tag(text) if contains(text, "mise run release ")

writes_a_tag(text) if {
	some line in split(text, "\n")
	endswith(trim_space(line), "mise run release")
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s creates or deletes a tag", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	some step in job_steps(path, name)
	writes_a_tag(step_text(step))
}

# THE FREEZE: every lander and the cut read it inside `main-writer`. `land` is
# the release itself, the one writer the freeze exists to protect.
freeze_owed(path, name) if {
	writes_main(path, name)
	path != release_land
}

freeze_owed(path, name) if dispatches_build(path, name)

# THE FREEZE IS OWED AT EVERY RELEASE PIN (CLOUD-2548). `release in-flight`
# first shipped in 0.0.217 and `main` pins it, so every writer of `main` can run
# the step, and the landers carry it. CLOUD-2515's threshold at 0.0.219 existed
# only so the landers' own follow-up could land after the pin that carries the
# verb; that follow-up deleted it.
#
# A SOURCE PIN ARMS NOTHING. It is `install:local`'s, never lands (`engine
# gate`'s `source_never_lands`), and arming on it only made every cloud
# session's local gates refuse a wire `main` cannot carry yet.
freeze_runnable if {
	not input.tree.documents["batten.toml"].engine.source
}

test_the_freeze_applies_at_every_release_pin if {
	freeze_runnable with input as {"tree": {"documents": {"batten.toml": {"engine": {"release": "v0.0.217"}}}}}
	freeze_runnable with input as {"tree": {"documents": {"batten.toml": {"engine": {"release": "v0.0.218"}}}}}
	freeze_runnable with input as {"tree": {"documents": {"batten.toml": {"engine": {"release": "v0.1.0"}}}}}
	not freeze_runnable with input as {"tree": {"documents": {"batten.toml": {"engine": {"source": "abc"}}}}}
	freeze_runnable with input as {"tree": {"documents": {"batten.toml": {}}}}
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s writes main without the release freeze", [name])}],
} if {
	release_path_adopted
	freeze_runnable
	some path, doc in workflow
	some name, _ in doc.jobs
	freeze_owed(path, name)
	not contains(job_text(path, name), "release in-flight")
}

# THE CUT IS GATED ON THE SETTINGS, THE FREEZE AND THE UNUSABLE-VERSION BUMP, and
# so is opening the release PR: nothing is readied or cut before B2.
cut_gates := ["release settings", "release in-flight", "release bump-unusable"]

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("the cut %s has no %s", [name, gate])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	dispatches_build(path, name)
	some gate in cut_gates
	not contains(job_text(path, name), gate)
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s opens the release PR without the settings gate", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	contains(job_text(path, name), "mise run release-pr")
	not contains(job_text(path, name), "release settings")
}

# `land` CHECKS OUT `main`, so every predicate it runs is `main`'s code, and
# moves the ref with the PAT, so the push fires workflows.
checks_out_main(job) if {
	some step in job.steps
	startswith(object.get(step, "uses", ""), "actions/checkout@")
	step["with"].ref == "main"
}

uses_the_pat(step) if {
	some _, value in object.get(step, "env", {})
	value == "${{ secrets.RELEASE_PLZ_TOKEN }}"
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": release_land}, {"artifact": "land checks out something other than main"}],
} if {
	release_path_adopted
	job = workflow[release_land].jobs.land
	not checks_out_main(job)
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": release_land}, {"artifact": "land moves main without RELEASE_PLZ_TOKEN"}],
} if {
	release_path_adopted
	some step in job_steps(release_land, "land")
	contains(step_all(step), "git/refs/heads/main")
	not uses_the_pat(step)
}

# The bump is a commit the cut writes onto the release branch: with the PAT, so
# the move fires the CI that grades the bumped head.
pushes_with_the_pat(step) if uses_the_pat(step)

writes_the_bump(step) if contains(step_text(step), "release bump-unusable")

writes_the_bump(step) if contains(step_text(step), "git push")

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("the cut %s pushes the bump without RELEASE_PLZ_TOKEN", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	dispatches_build(path, name)
	some step in job_steps(path, name)
	writes_the_bump(step)
	not pushes_with_the_pat(step)
}

# ONE DISPATCHER of the build: the cut.
violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s dispatches release-artifacts", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	dispatches_build(path, name)
	path != ".github/workflows/auto-release-land.yml"
}

# `ci` GRADES WITH `main`'s PREDICATE, ON THE PR HEAD SHA: a worktree of the
# trunk built by `--manifest-path`, and an argument bound to the head SHA —
# never `HEAD`, which is the synthetic merge commit.
graded_by_the_trunk(step) if {
	contains(step_text(step), "--manifest-path")
	contains(step_text(step), "--config-from origin/main")
	some other in job_steps(".github/workflows/ci.yml", "batten-check")
	contains(step_text(other), "git worktree add")
	contains(step_text(other), "origin/main")
}

names_the_head_sha(step) if {
	some var, value in object.get(step, "env", {})
	value == "${{ github.event.pull_request.head.sha }}"
	contains(step_text(step), sprintf("--arg-env %s ", [var]))
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": ".github/workflows/ci.yml"}, {"artifact": "ci grades release-path with the head's own predicate"}],
} if {
	release_path_adopted
	some step in job_steps(".github/workflows/ci.yml", "batten-check")
	posts_release_path(step)
	not graded_by_the_trunk(step)
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": ".github/workflows/ci.yml"}, {"artifact": "ci grades release-path on something other than the PR head SHA"}],
} if {
	release_path_adopted
	some step in job_steps(".github/workflows/ci.yml", "batten-check")
	posts_release_path(step)
	not names_the_head_sha(step)
}

# `cleanup` DISCARDS ON A BUILD FAILURE ONLY: never after the bake, so recovery
# by re-running the bake, or `release-land.yml`'s `land`, always finds its draft
# (CLOUD-2287: the bake is the build's last job now).
violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": release_artifacts}, {"artifact": sprintf("%s discards after the bake", [name])}],
} if {
	release_path_adopted
	some name, job in workflow[release_artifacts].jobs
	name != "bake"
	contains(job_text(release_artifacts, name), "release discard")
	"bake" in needs_of(job)
}

# THE PRE-B2 SEAL: `final` needs a job that runs the predicate with `--seal`, so
# before the server requires `release-path` no head pinning an unverified
# release passes the one check it does require.
final_sealed if {
	ci = workflow[".github/workflows/ci.yml"]
	some name in needs_of(ci.jobs.final)
	some step in object.get(ci.jobs[name], "steps", [])
	contains(step_text(step), "release path")
	contains(step_text(step), "--seal")
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": ".github/workflows/ci.yml"}, {"artifact": "final does not fail on an unverified pin"}],
} if {
	release_path_adopted
	workflow[".github/workflows/ci.yml"]
	not final_sealed
}

# A PUBLISH IS A NON-LATEST PRE-RELEASE, and a create is a draft: nothing is
# visible before it is complete, and nothing is latest before `main` pins it.
publishes_bare(text) if {
	contains(text, "gh release edit")
	contains(text, "--draft=false")
	not contains(text, "--prerelease")
}

publishes_bare(text) if {
	contains(text, "gh release create")
	not contains(text, "--draft")
}

violation contains {
	"rule": "release ship other",
	"verdict": "release wire wrong",
	"subjects": [{"path": path}, {"artifact": sprintf("%s publishes without --prerelease or creates without --draft", [name])}],
} if {
	release_path_adopted
	some path, doc in workflow
	some name, _ in doc.jobs
	some step in job_steps(path, name)
	publishes_bare(step_text(step))
}

# --- could not look -----------------------------------------------------------
#
# A DECLARED SOURCE THAT WOULD NOT PARSE is not an absent one. Absent is
# not-applicable — this tree runs no such workflow — and unparsed means the
# boundary tried and failed. Spelling those the same way is how a gate reports
# green over a file it never read.
violation contains {
	"rule": "job run other",
	"verdict": "workflow read unread",
	"subjects": [{"path": path}],
} if {
	some path, _ in input.tree.missing
	endswith(path, ".yml")
}

# --- cases --------------------------------------------------------------------
#
# The load-time tier. It pins the predicate; it cannot prove the ENGINE builds
# the documents these rules read, which is `crates/batten/tests/ci_parity.rs`'s
# job and the reason that file exists.

# --- a foreign runner's cargo invocation is `test:cargo`'s own ----------------
#
# CLOUD-662, and the last of `ci-local-parity`'s forty predicates to port
# (CLOUD-1161). The task-parity property above exempts a foreign runner, and
# correctly: there is no local Windows, so "a free local run would have caught
# it" is simply false there. What that exemption COSTS is this — the foreign
# job's command is a second spelling of `test:cargo`'s body, accurate today and
# only today. Change the task and every Linux leg follows it while the foreign
# leg keeps running the old command, green on work it no longer covers.
# `job run other` cannot object, because its exemption is per JOB, not per
# property.
#
# WHY THIS READS THE MANIFEST RATHER THAN `mise tasks info`, stated because the
# retired program refused to: it objected that a second reader of the task body
# is a second AUTHORITY over a graph mise owns, and that objection is real. What
# makes it affordable here is that the two readings are the same bytes —
# `test:cargo` carries no template, no `depends` body and no argument
# substitution, so `mise tasks info --json`'s `.run` IS the manifest string. The
# bound is exactly that: the day `test:cargo` grows a template, this reads the
# unexpanded form and the two authorities can disagree. A module cannot spawn
# (`RuleKind::scopes` pairs every spawning kind with `RuleScope::Tree`), so the
# alternative was not a better reading — it was no gate at all.
#
# NO REGEX, AND THAT IS NOT A REGISTRY DODGE. The shapes here are two fixed
# affixes, so `startswith`/`trim_prefix` decide them exactly; a `[[pattern]]` row
# would add a spelling to look up without adding anything to decide.

# The task's own cargo invocation, lifted out of the `if ! <cmd>; then exit 1; fi`
# guard the body wraps it in. A partial rule rather than a function: a body with
# no such line yields nothing, which is what the could-not-look clause reads.
task_cargo contains cmd if {
	some raw in split(task_run("test:cargo"), "\n")
	trimmed := trim_space(raw)
	startswith(trimmed, "if ! cargo ")
	endswith(trimmed, "; then exit 1; fi")
	cmd := trim_suffix(trim_prefix(trimmed, "if ! "), "; then exit 1; fi")
}

# THE BODY THAT IS THE STATEMENT (CLOUD-843). A one-argv `test:cargo` needs no
# guard lifted off it — the whole line is the statement a foreign leg must spell
# after `mise exec -- `. A step-cache line is EXCLUDED: it starts `cargo run` too,
# and read whole it would demand the foreign leg spell the cache it has no use for.
# EVERY `step` verb, not `run` alone: a `step check` or `step record` line is the
# same cache, and reading one as the statement would call a body that runs no suite
# a body that states one.
task_cargo contains trimmed if {
	some raw in split(task_run("test:cargo"), "\n")
	trimmed := trim_space(raw)
	startswith(trimmed, "cargo ")
	not contains(trimmed, " -- step ")
}

# AND THE STATEMENT THE STEP CACHE RUNS (CLOUD-843, CLOUD-1891). `test:cargo`
# ships as `cargo run --quiet -p batten -- step run test:cargo -- <cmd>`: the
# receipt bracket the retired body spelled in shell, as one verb. Its tail after
# `step run test:cargo -- ` is what a foreign leg, which has no receipt to
# consult, must still spell. Split on the WHOLE wrapper rather than on ` -- `,
# because the `cargo run` spelling carries two of them and the statement may
# carry a third of its own.
task_cargo contains cmd if {
	some raw in split(task_run("test:cargo"), "\n")
	parts := split(trim_space(raw), " step run test:cargo ")
	count(parts) == 2

	# The step's own options (`--shards N`, 649cc9ce4) sit before `--`; the
	# statement is everything after it.
	tail := split(concat("", [" ", parts[1]]), " -- ")
	count(tail) == 2
	cmd = tail[1]
	startswith(cmd, "cargo ")
}

# Every foreign-runner cargo invocation, EXCLUDING a `--no-run` build. A build
# that compiles and executes nothing cannot go green on work it no longer
# covers, because it covers none. That exemption also defends itself: a job
# gaining `--no-run` drops out of the anti-vacuity term below, so the tree
# refuses rather than silently ceasing to test.
foreign_cargo contains [path, number, cmd] if {
	some path, file_lines in input.tree.lines
	some index, line in file_lines
	not contains(line, " --no-run")
	stripped := trim_prefix(trim_space(line), "- ")
	startswith(stripped, "run: mise exec -- cargo ")
	cmd := trim_space(trim_prefix(stripped, "run:"))
	number := index + 1
}

violation contains {
	"rule": "cargo spelling wrong",
	"verdict": "cargo spelling other",
	"subjects": [{"path": path, "line": number}, {"artifact": cmd}],
} if {
	governed
	some [path, number, cmd] in foreign_cargo
	some declared in task_cargo
	cmd != concat("", ["mise exec -- ", declared])
}

# COULD-NOT-LOOK IS A FAILURE, NEVER A PASS, for the reason a dead gate and a
# clean tree are byte-identical on the decision surface. Both arms are guarded on
# the manifest actually declaring `test:cargo`: a tree that runs no cargo suite
# is not answering this question, and refusing it would fire on every fixture
# that carries a copy of this config and none of its subjects.
violation contains {
	"rule": "cargo spelling wrong",
	"verdict": "cargo reach absent",
	"subjects": [{"count": 0}],
} if {
	governed
	input.tree.documents["mise.toml"].tasks["test:cargo"]
	count(task_cargo) > 0
	count(foreign_cargo) == 0
}

violation contains {
	"rule": "cargo spelling wrong",
	"verdict": "task read unread",
	"subjects": [{"artifact": "test:cargo"}],
} if {
	governed
	input.tree.documents["mise.toml"].tasks["test:cargo"]
	count(task_cargo) == 0
}

# --- `verify` runs under CI's environment (CLOUD-2588) ------------------------
#
# A value that differs under `$CI` is one `verify` never runs under, so whatever
# depends on it is proven only in CI: on #1209 every declared Cargo row read
# `suite-did-not-run` on four CI legs because the sweep inherited
# `NEXTEST_PROFILE=ci`, which no local lap had run under. So no `[env]` or
# `[vars]` value, and no task's own `env`, reads a forge discriminator at all,
# and the environment is the same in both places by construction.
#
# WHAT COUNTS AS A READ IS ONE DECLARED PATTERN, `ci-discriminator-read`, whose
# `[[pattern]]` row in `batten.toml` states it: every accessor over every
# discriminator, any whitespace, and whole names, so `env.CI_FANIN_CHECK`, which
# this manifest sets the same everywhere, is not refused.

# A value's template text: a string, or mise's table form's `value`. Read as
# the field, never a serialisation of the table, which escapes the quotes a
# double-quoted accessor carries.
env_text(value) := value if is_string(value)

env_text(value) := object.get(value, "value", "") if is_object(value)

reads_ci(value) if {
	regex.match(data.batten.patterns["ci-discriminator-read"], env_text(value))
}

ci_forks contains key if {
	some key, value in manifest_env
	reads_ci(value)
}

# `[vars]` renders as `[env]` does, and an `[env]` value can carry one through.
ci_forks contains sprintf("vars.%s", [key]) if {
	some key, vars_value in object.get(input.tree.documents["mise.toml"], "vars", {})
	reads_ci(vars_value)
}

# Inlined, for the `[tasks.deny]` reason the manifest's header records.
ci_forks contains sprintf("%s.env.%s", [name, key]) if {
	some name, task in input.tree.documents["mise.toml"].tasks
	some key, task_value in object.get(task, "env", {})
	reads_ci(task_value)
}

violation contains {
	"rule": "manifest state unseen",
	"verdict": "manifest state unseen",
	"subjects": [{"path": "mise.toml"}, {"artifact": key}],
} if {
	governed
	some key in ci_forks
}

sound_manifest := {
	"tasks": {
		"verify": {"run": "mise run verify:gated\nmise run test:bats"},
		"verify:gated": {"run": "mise run lint", "depends": ["ci", "cross-check"]},
		"test:cargo": {"run": "if ! cargo nextest run --workspace; then exit 1; fi"},
		# THE TWO LANES THE COVERING RELATION IS ABOUT. The anti-vacuity clause
		# judges every declared pair against the manifest, so a fixture omitting
		# them would report a stale cover over a tree that simply has no lanes —
		# and `test_a_sound_tree_is_clean` would be pinning that, not cleanliness.
		"ci": {"depends": ["hooks", "deny"]},
		"hooks": {"run": "hk check --all"},
		"ci:quick": {"run": "hk check --all --profile '!slow'"},
		# AND THE TWO THE APPROXIMATION RELATION IS ABOUT, present for exactly the
		# reason stated one comment up. Both bodies must name the declared triple
		# or `approximation_holds` fails, and `verify:gated` must reach the
		# approximator or `lane_reaches` does — so a fixture carrying neither would
		# have `test_a_sound_tree_is_clean` pinning a stale admission rather than a
		# clean tree.
		"cross-check": {"run": "for t in x86_64-pc-windows-gnu x86_64-unknown-linux-musl; do cargo check --target \"$t\"; done"},
		"test:musl": {"run": "if ! cargo nextest run --workspace --target x86_64-unknown-linux-musl; then exit 1; fi"},
	},
	"env": {
		"CI_REQUIRED_CHECKS": "ci,musl,final",
		"CI_FANIN_CHECK": "final",
		"CI_FANIN_WORKFLOW": ".github/workflows/ci.yml",
	},
}

# The lease step every job that can start immediately carries first.
lease_first := {"name": "Landing lease precondition", "run": "bash -c \"$body\" || exit 0"}

sound_workflow := {
	"on": {"pull_request": {"types": ["opened", "ready_for_review"]}},
	"jobs": {
		"ci": {
			"name": "ci",
			"runs-on": "ubuntu-latest",
			"steps": [lease_first, {"run": "mise run lint"}],
		},
		# THE APPROXIMATED LANE'S OWN JOB. Arm three of the admission requires the
		# exempted task to still be run by a pull-request job, so the exemption
		# moves a lane off the LOCAL gate and nowhere else. A fixture without this
		# job would make `test_a_sound_tree_is_clean` pin a stale admission.
		"musl": {
			"name": "musl",
			"runs-on": "ubuntu-latest",
			"steps": [lease_first, {"run": "mise run test:musl"}],
		},
		# The fan-in is exempt from the lease clause for a REASON rather than by
		# enumeration: it cannot start before its dependencies are terminal.
		"final": {
			"name": "final",
			"if": "${{ always() }}",
			"runs-on": "ubuntu-latest",
			"needs": ["ci"],
			"steps": [{"run": "echo done"}],
		},
	},
}

# The watcher every live bot lane owes, scoped at the TRIGGER.
sound_lander := {
	"on": {"workflow_run": {"branches": ["renovate/**", "release-plz-**"]}},
	"jobs": {"land": {"steps": [{"run": "mise run land"}]}},
}

sound_renovate := {
	"draftPR": true,
	"rebaseWhen": "behind-base-branch",
	"prConcurrentLimit": 1,
	"minimumReleaseAge": "3 days",
	"vulnerabilityAlerts": {"enabled": true},
	"packageRules": [{"semanticCommitType": "ci"}],
	"enabledManagers": ["cargo", "github-actions", "mise"],
}

sound_input := {"tree": {
	"documents": {
		"mise.toml": sound_manifest,
		".github/workflows/ci.yml": sound_workflow,
		".github/workflows/land.yml": sound_lander,
		"renovate.json5": sound_renovate,
		"release-plz.toml": {"pr": {"pr_draft": true}},
	},
	"lines": {
		# THE DECLARATION SITS AT THE CONSTRUCTOR, rendered the way rustfmt
		# renders the real call: `abandon_reads_declaration` binds the two
		# within three lines of each other since review of #848, so a fixture
		# spelling them independently is no longer sound.
		"crates/batten/src/lib.rs": [
			"let fanin = land::FanIn::from_workflow_path(",
			"    std::env::var(\"CI_FANIN_WORKFLOW\").unwrap_or_default(),",
			");",
			"let report = land::abandon(&repo, &sha, &fanin);",
		],
		# The foreign leg the anti-vacuity term needs a subject from: without it a
		# clean fixture would be clean because nothing was looked at.
		".github/workflows/rust.yml": ["      - run: mise exec -- cargo nextest run --workspace"],
	},
	"tracked": ["mise.toml", ".github/workflows/ci.yml"],
	"missing": {},
}}

# The tree over `sound_input` with one document replaced.
swap(key, doc) := out if {
	docs := object.union(object.remove(sound_input.tree.documents, [key]), {key: doc})
	out := {"tree": object.union(object.remove(sound_input.tree, ["documents"]), {"documents": docs})}
}

# --- a release leg's provisioning list (CLOUD-1786) --------------------------

# The dist job as `release-artifacts.yml` carries it, reduced to the two steps
# this arm reads. Built here rather than pasted from the real workflow: a fixture
# carrying the shipped file would re-assert the file under test.
release_leg(provisioning) := {
	"on": {"release": {"types": ["published"]}},
	"jobs": {"dist": {
		"runs-on": "ubuntu-latest",
		"steps": [
			object.union({"uses": "owner/mise-action@3c2e0cf8"}, provisioning),
			{"run": "mise run dist x86_64-unknown-linux-gnu"},
		],
	}},
}

# THE DEFECT: every pinned tool on every leg, so an unrelated tool's registry
# outage costs a platform binary. This is v0.0.160's shape.
test_a_release_leg_that_installs_everything_is_refused if {
	found := violation with input as swap(".github/workflows/release-artifacts.yml", release_leg({"with": {"version": "2026.9.1"}}))
	some f in found
	f.verdict == "job list loose"
	some s in f.subjects
	s.artifact == "dist"
}

# ANTI-VACUITY. Without this the arm is satisfied by a clause refusing every
# release leg, which is a gate that never passes.
test_a_release_leg_that_names_its_tools_is_clean if {
	narrowed = release_leg({"with": {"version": "2026.9.1", "install_args": "rust zig"}})
	found := violation with input as swap(".github/workflows/release-artifacts.yml", narrowed)
	every f in found {
		f.verdict != "job list loose"
	}
}

# AN EMPTY STRING IS NOT A LIST. `mise-action` reads it as "install everything",
# so a half-finished narrowing must not read as a finished one.
test_an_empty_provisioning_list_is_refused if {
	empty = release_leg({"with": {"version": "2026.9.1", "install_args": ""}})
	found := violation with input as swap(".github/workflows/release-artifacts.yml", empty)
	some f in found
	f.verdict == "job list loose"
}

# NOT-APPLICABLE, NEVER A VACUOUS PASS. A job that builds no release artifact has
# nothing to answer for here, whatever it provisions.
test_a_job_that_builds_no_artifact_is_not_this_arms_business if {
	other := {
		"on": {"release": {"types": ["published"]}},
		"jobs": {"notes": {
			"runs-on": "ubuntu-latest",
			"steps": [{"uses": "owner/mise-action@3c2e0cf8"}, {"run": "mise run release-notes"}],
		}},
	}
	found := violation with input as swap(".github/workflows/release-artifacts.yml", other)
	every f in found {
		f.verdict != "job list loose"
	}
}

# --- the foreign cargo spelling ----------------------------------------------

# A foreign leg running something `test:cargo` does not declare is the whole
# defect: the Linux legs follow the task, this one does not, and `job run other`
# cannot see it because its exemption is per job.
test_a_foreign_leg_running_a_different_cargo_is_refused if {
	drifted := object.union(sound_input.tree.lines, {".github/workflows/rust.yml": ["      - run: mise exec -- cargo nextest run --workspace --all-features"]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": drifted})}
	some f in found
	f.verdict == "cargo spelling other"
}

# THE ANTI-VACUITY TERM. Every clause above judges a foreign leg; none of them
# fires when there is no foreign leg to judge, and a tree that lost its Windows
# coverage would report clean for exactly that reason.
test_a_tree_with_no_foreign_cargo_leg_is_refused if {
	# `object.union` is a DEEP merge, so unioning `{"lines": {}}` over the tree
	# KEEPS every existing key and removes nothing — the removal has to be an
	# explicit `object.remove` or this case tests the sound tree twice.
	blank := object.union(object.remove(sound_input.tree, ["lines"]), {"lines": {}})
	found := violation with input as {"tree": blank}
	some f in found
	f.verdict == "cargo reach absent"
}

# A `--no-run` build compiles and executes nothing, so it covers nothing and
# cannot drift onto work it no longer covers. It is exempt from the comparison
# AND does not count toward the term above, so a leg that gains `--no-run`
# refuses rather than silently ceasing to test.
test_a_no_run_build_is_exempt_and_does_not_satisfy_the_term if {
	only_no_run := object.union(sound_input.tree.lines, {".github/workflows/rust.yml": ["      - run: mise exec -- cargo nextest run --no-run --workspace"]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": only_no_run})}
	some f in found
	f.verdict == "cargo reach absent"
}

# A manifest whose `test:cargo` carries no readable cargo line is could-not-look,
# never a pass: the comparison has lost its right-hand side.
test_a_task_yielding_no_cargo_line_is_refused if {
	blind := object.union(sound_manifest.tasks, {"test:cargo": {"run": "cargo run --quiet -p batten -- step check test:cargo"}})
	found := violation with input as swap("mise.toml", object.union(sound_manifest, {"tasks": blind}))
	some f in found
	f.verdict == "task read unread"
}

# THE STATEMENT AS THE WHOLE BODY (CLOUD-843). A one-argv `test:cargo` still
# yields its statement: a foreign leg spelling it is clean, and one that drifts
# from it is refused exactly as it was against the guarded form.
test_a_body_that_is_the_statement_yields_it if {
	bare := object.union(sound_manifest.tasks, {"test:cargo": {"run": "cargo nextest run --workspace"}})
	count(violation) == 0 with input as swap("mise.toml", object.union(sound_manifest, {"tasks": bare}))
}

test_a_foreign_leg_drifting_from_a_bare_statement_is_refused if {
	bare := object.union(sound_manifest.tasks, {"test:cargo": {"run": "cargo nextest run --workspace --locked"}})
	found := violation with input as swap("mise.toml", object.union(sound_manifest, {"tasks": bare}))
	some f in found
	f.verdict == "cargo spelling other"
}

# THE STEP CACHE'S TAIL IS THE STATEMENT, in the spelling the tree ships.
test_a_wrapped_statement_yields_its_tail if {
	wrapped := object.union(
		sound_manifest.tasks,
		{"test:cargo": {"run": "cargo run --quiet -p batten -- step run test:cargo -- cargo nextest run --workspace"}},
	)
	count(violation) == 0 with input as swap("mise.toml", object.union(sound_manifest, {"tasks": wrapped}))
}

# STEP OPTIONS BEFORE `--` ARE THE WRAPPER'S, NEVER THE STATEMENT'S: the shipped
# task passes `--shards` (649cc9ce4), and a parse that split on the bare
# `step run test:cargo -- ` read no statement and refused the tree as unread.
test_a_wrapped_statement_with_step_options_yields_its_tail if {
	wrapped := object.union(
		sound_manifest.tasks,
		{"test:cargo": {"run": "cargo run --quiet -p batten -- step run test:cargo --shards 4 -- cargo nextest run --workspace"}},
	)
	count(violation) == 0 with input as swap("mise.toml", object.union(sound_manifest, {"tasks": wrapped}))
}

# AND IT IS STILL COMPARED: a foreign leg drifting from the wrapped tail refuses.
test_a_foreign_leg_drifting_from_a_wrapped_statement_is_refused if {
	wrapped := object.union(
		sound_manifest.tasks,
		{"test:cargo": {"run": "cargo run --quiet -p batten -- step run test:cargo -- cargo nextest run --workspace --locked"}},
	)
	found := violation with input as swap("mise.toml", object.union(sound_manifest, {"tasks": wrapped}))
	some f in found
	f.verdict == "cargo spelling other"
}

# A SEQUENCE BODY IS READ ENTRY BY ENTRY: `test:musl` as a `run` array still
# names the triple its approximation rests on.
test_a_sequence_body_is_read_entry_by_entry if {
	sequence := object.union(sound_manifest.tasks, {"test:musl": {"run": [
		"mise run target-ensure x86_64-unknown-linux-musl",
		"cargo nextest run --workspace --target x86_64-unknown-linux-musl",
	]}})
	count(violation) == 0 with input as swap("mise.toml", object.union(sound_manifest, {"tasks": sequence}))
}

test_a_sound_tree_is_clean if {
	count(violation) == 0 with input as sound_input
}

hooked(hk_lines) := out if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"ci": {"name": "ci", "runs-on": "ubuntu-latest", "steps": [lease_first, {"run": "mise run smoke"}]}},
	}
	base = swap(".github/workflows/ci.yml", wf)
	out := {"tree": object.union(base.tree, {"lines": object.union(base.tree.lines, {"hk.pkl": hk_lines})})}
}

test_a_task_an_hk_step_runs_is_one_verify_runs if {
	found := violation with input as hooked(["  [\"smoke\"] {", "    check = \"mise run smoke\""])
	every f in found {
		f.verdict != "task run missing"
	}
}

# The regression the clause exists to end: a name in a COMMENT is not a step.
test_a_task_named_only_in_an_hk_comment_is_refused if {
	found := violation with input as hooked(["  // `mise run smoke` is not run here"])
	some f in found
	f.verdict == "task run missing"
}

# A CI job linking two triples as matrix legs of `link`, which `verify:gated`
# runs as `verify_runs`, and whose own body is `body`.
legged(verify_runs, body) := legged_over({"target": ["a-darwin", "x-darwin"]}, verify_runs, body)

# `legged` over the matrix `matrix`, in whichever shape it is spelled.
legged_over(matrix, verify_runs, body) := out if {
	wf := object.union(sound_workflow, {"jobs": object.union(sound_workflow.jobs, {"link": {
		"name": "link (${{ matrix.target }})",
		"runs-on": "ubuntu-latest",
		"strategy": {"matrix": matrix},
		"steps": [lease_first, {"run": "mise run link --", "env": {"T": "${{ matrix.target }}"}}],
	}})})
	gated := object.union(sound_manifest.tasks["verify:gated"], {"run": concat("\n", ["mise run lint", verify_runs])})
	link := {"usage": "arg \"[target]\" {\n  choices \"a-darwin\" \"x-darwin\"\n}", "run": body}
	tasks := object.union(sound_manifest.tasks, {"verify:gated": gated, "link": link})
	base := swap(".github/workflows/ci.yml", wf)
	docs := object.union(base.tree.documents, {"mise.toml": object.union(sound_manifest, {"tasks": tasks})})
	out := {"tree": object.union(object.remove(base.tree, ["documents"]), {"documents": docs})}
}

# THE SHAPE `darwin-link` HAD: run bare, linking only the triple it defaulted to.
test_a_ci_leg_verify_never_runs_is_refused if {
	found := violation with input as legged("mise run link", "zigbuild --target {{usage.target}}")
	some f in found
	f.verdict == "task run missing"
	some s in f.subjects
	s.artifact == "link x-darwin"
}

# `dist.yml`'s SHAPE: legs as `include:` entries are legs all the same.
test_an_include_shaped_leg_verify_never_runs_is_refused if {
	include := {"include": [{"target": "a-darwin", "runner": "r"}, {"target": "x-darwin", "runner": "r"}]}
	found := violation with input as legged_over(include, "mise run link", "zigbuild --target {{usage.target}}")
	some f in found
	f.verdict == "task run missing"
	some s in f.subjects
	s.artifact == "link x-darwin"
}

# THE REVIEW'S FALSE GREEN: the triple named only where another task installs
# it, while the link itself builds the other one. The leg is never linked.
test_a_leg_named_only_by_a_delegated_task_is_refused if {
	body := "mise run target-ensure a-darwin\nmise run target-ensure x-darwin\nzigbuild --target a-darwin"
	found := violation with input as legged("mise run link", body)
	some f in found
	f.verdict == "task run missing"
	some s in f.subjects
	s.artifact == "link x-darwin"
}

test_a_bare_run_whose_body_names_every_leg_reaches_them if {
	found := violation with input as legged("mise run link", "zigbuild --target a-darwin --target x-darwin")
	every f in found {
		f.verdict != "task run missing"
	}
}

test_a_leg_verify_names_with_the_task_is_reached if {
	found := violation with input as legged("mise run link a-darwin\nmise run link x-darwin", "zigbuild --target {{usage.target}}")
	every f in found {
		f.verdict != "task run missing"
	}
}

# A `trigger` workflow calling `reusable.yml`, whose one job runs `smoke`.
called_by(trigger) := out if {
	caller := {
		"on": {trigger: {"types": ["opened"]}},
		"jobs": {
			"ci": {"name": "ci", "runs-on": "ubuntu-latest", "steps": [lease_first]},
			"dist": {"uses": "./.github/workflows/reusable.yml"},
		},
	}
	reusable := {
		"on": {"workflow_call": {}},
		"jobs": {"leg": {"name": "leg", "runs-on": "ubuntu-latest", "steps": [{"run": "mise run smoke"}]}},
	}
	base = swap(".github/workflows/ci.yml", caller)
	docs := object.union(base.tree.documents, {".github/workflows/reusable.yml": reusable})
	out := {"tree": object.union(object.remove(base.tree, ["documents"]), {"documents": docs})}
}

# THE SHAPE `dist.yml` HAS: called from a pull request, its tasks are CI's.
test_a_task_a_called_workflow_runs_verify_does_not_is_refused if {
	found := violation with input as called_by("pull_request")
	some f in found
	f.verdict == "task run missing"
	some s in f.subjects
	s.path == ".github/workflows/reusable.yml"
}

# Called only from a workflow no pull request triggers, it gates no pull request.
test_a_workflow_called_off_the_pull_request_is_not_judged if {
	found := violation with input as called_by("push")
	every f in found {
		f.verdict != "task run missing"
	}
}

test_a_ci_task_verify_does_not_run_is_refused if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"ci": {"name": "ci", "runs-on": "ubuntu-latest", "steps": [{"run": "mise run smoke"}]}},
	}
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "task run missing"
	some s in f.subjects
	s.artifact == "smoke"
}

# --- a task verify runs through a step graph (CLOUD-2785) ---------------------

# A CI job running `smoke`, a `verify:gated` that runs `step graph run g`, and a
# step row in group `group` whose `run` starts `smoke`.
graph_reached(group) := out if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"ci": {"name": "ci", "runs-on": "ubuntu-latest", "steps": [lease_first, {"run": "mise run smoke"}]}},
	}
	base = swap(".github/workflows/ci.yml", wf)
	manifest = base.tree.documents["mise.toml"]
	gated := object.union(object.get(manifest.tasks, "verify:gated", {}), {"run": ["batten step graph run g"]})
	tasks := object.union(manifest.tasks, {"verify:gated": gated})
	config := object.union(
		object.get(base.tree.documents, "batten.toml", {}),
		{"step": [{"id": "gate:smoke", "group": group, "run": ["mise", "run", "smoke"]}]},
	)
	docs := object.union(base.tree.documents, {"mise.toml": object.union(manifest, {"tasks": tasks}), "batten.toml": config})
	out := {"tree": object.union(object.remove(base.tree, ["documents"]), {"documents": docs})}
}

test_a_ci_task_a_graph_group_verify_runs_starts_is_not_missing if {
	found := violation with input as graph_reached("g")
	every f in found {
		f.verdict != "task run missing"
	}
}

# The same row in a group no `step graph run` line names starts nothing verify
# runs, so the task is still CI-only.
test_a_ci_task_in_a_group_nothing_runs_is_refused if {
	found := violation with input as graph_reached("h")
	some f in found
	f.verdict == "task run missing"
	some s in f.subjects
	s.artifact == "smoke"
}

# --- a lane verify runs by containment rather than by name --------------------

# THE SUBTRACTION THIS RELATION EXISTS FOR. `ci:quick` is `hooks` with a profile
# filter, so a `verify` that names both runs every non-slow step twice. Naming
# only the wide lane has to stay parity-clean, or the duplication is load-bearing.
test_a_ci_job_running_the_narrowed_lane_is_covered if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"ci": {"name": "ci", "runs-on": "ubuntu-latest", "steps": [lease_first, {"run": "mise run ci:quick"}]}},
	}
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	every f in found {
		f.verdict != "task run missing"
	}
}

# THE REGRESSION THIS PR'S SUBTRACTION OWES A MECHANISM. Permitting the narrowed
# lane to go unnamed is only half the change: naming BOTH is now the defect, and
# nothing else in this module notices it. This is the shape `verify:gated` carried
# — `ci` and `ci:quick` side by side, so every non-slow hk step ran twice a lap.
test_a_depends_list_naming_a_lane_and_its_cover_is_refused if {
	both := object.union(
		object.remove(sound_manifest.tasks, ["verify:gated"]),
		{"verify:gated": {"run": "mise run lint", "depends": ["ci", "ci:quick"]}},
	)
	m := object.union(object.remove(sound_manifest, ["tasks"]), {"tasks": both})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "task run duplicate"
	some sub in f.subjects
	sub.artifact == "ci:quick"
}

# REACHED THROUGH A NAMED TASK, NOT ONLY NAMED DIRECTLY. `ci:quick` sat beside
# `ci`, and `ci` is what depends on `hooks` — a rule that only caught the pair
# spelled `ci:quick` beside `hooks` would have missed the tree it was written for.
# This is the case that pins the indirect arm.
test_a_cover_reached_through_a_named_task_is_still_a_duplicate if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "task run duplicate"
	}

	both := object.union(
		object.remove(sound_manifest.tasks, ["verify:gated"]),
		{"verify:gated": {"run": "mise run lint", "depends": ["ci", "ci:quick"]}},
	)
	m := object.union(object.remove(sound_manifest, ["tasks"]), {"tasks": both})
	dup := violation with input as swap("mise.toml", m)
	some f in dup
	f.verdict == "task run duplicate"
}

# THE MIRROR: naming ONLY the wide lane is the shape this change moves the tree
# to, and it must be silent. Without this the rule above could be one that fires
# on every `depends` list carrying `ci`, which would refuse the fix along with the
# defect.
test_naming_only_the_covering_lane_is_clean if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "task run duplicate"
	}
}

# THE ANTI-VACUITY TERM FOR THE DATA. A declared pair is an exemption from
# parity, and an exemption whose reason has stopped being true is the silent hole
# the pair was permitted in order to avoid. Here `ci:quick` is respelled to a body
# `hooks` does not subsume — the shape a lane gains when someone changes what it
# runs and forgets it was claimed as covered.
test_a_declared_cover_whose_bodies_no_longer_hold_is_refused if {
	# NOT MERELY A DIFFERENT PROFILE: `hk check --all --profile slow` is still
	# `hooks`' body with words appended, so it would satisfy the relation and this
	# case would pass over a predicate that never fired. The drift that matters is
	# a lane that stops being the same invocation at all.
	drifted := object.union(sound_manifest.tasks, {"ci:quick": {"run": "cargo nextest run --workspace"}})
	found := violation with input as swap("mise.toml", object.union(sound_manifest, {"tasks": drifted}))
	some f in found
	f.verdict == "task cover stale"
	some sub in f.subjects
	sub.artifact == "ci:quick"
}

# THE PREFIX HAS A DIRECTION. `hooks` must be a prefix of `ci:quick`, never the
# other way about: a covering body that merely STARTS like the covered one proves
# nothing about what the rest of it does. With the bodies swapped the assertion is
# false and must be refused rather than read as coverage in either direction.
test_the_covering_body_must_be_the_prefix_not_the_suffix if {
	swapped := object.union(sound_manifest.tasks, {
		"hooks": {"run": "hk check --all --profile '!slow'"},
		"ci:quick": {"run": "hk check --all"},
	})
	found := violation with input as swap("mise.toml", object.union(sound_manifest, {"tasks": swapped}))
	some f in found
	f.verdict == "task cover stale"
}

# A RETIRED LANE IS A STALE COVER, not a vacuous pass. The pair names two tasks; a
# manifest that no longer declares one of them cannot bear the relation out, and
# reading an absent body as satisfied is how the exemption would outlive its
# subject.
test_a_cover_naming_a_task_the_manifest_dropped_is_refused if {
	gone := object.remove(sound_manifest.tasks, ["ci:quick"])
	found := violation with input as swap("mise.toml", object.union(object.remove(sound_manifest, ["tasks"]), {"tasks": gone}))
	some f in found
	f.verdict == "task cover stale"
}

# CONTAINMENT IS NOT ENOUGH ON ITS OWN: the covering lane has to be one `verify`
# ACTUALLY REACHES. `ci:quick` is still a subset of `hooks` here, but nothing
# verify runs reaches `hooks` at all, so CI would be discovering a failure no local
# run could have caught — which is the property, and it must still fire.
test_a_covered_lane_verify_never_reaches_is_still_refused if {
	# `object.union` is a DEEP merge, so unioning `{"run": ...}` over `verify:gated`
	# would KEEP the `depends` that reaches `ci` and this case would be the sound
	# tree wearing a different hat. The key has to be removed outright.
	detached := object.union(
		object.remove(sound_manifest.tasks, ["verify:gated"]),
		{"verify:gated": {"run": "mise run lint"}},
	)
	m := object.union(object.remove(sound_manifest, ["tasks"]), {"tasks": detached})

	# AND THE SAME DEEP MERGE ONE LEVEL UP: unioning a replacement `mise.toml` over
	# `documents` merges it INTO the original, so `verify:gated` would get its
	# `depends` back and this case would test the sound tree again. Both documents
	# are removed before being put back.
	docs := object.union(
		object.remove(sound_input.tree.documents, ["mise.toml", ".github/workflows/ci.yml"]),
		{
			"mise.toml": m,
			".github/workflows/ci.yml": {
				"on": {"pull_request": {"types": ["opened"]}},
				"jobs": {"ci": {"name": "ci", "runs-on": "ubuntu-latest", "steps": [lease_first, {"run": "mise run ci:quick"}]}},
			},
		},
	)
	tree := object.union(object.remove(sound_input.tree, ["documents"]), {"documents": docs})
	found := violation with input as {"tree": tree}
	some f in found
	f.verdict == "task run missing"
	some sub in f.subjects
	sub.artifact == "ci:quick"
}

# THE FOREIGN-RUNNER EXEMPTION, and it is an allowlist of foreign labels rather
# than of Linux ones: there is no local Windows, so the premise "a free local run
# would have caught it" is simply false there.
test_a_windows_job_may_run_a_task_verify_does_not if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"win": {"name": "win", "runs-on": "windows-latest", "steps": [{"run": "mise run smoke"}]}},
	}
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	every f in found {
		f.verdict != "task run missing"
	}
}

# AN UNCLASSIFIED LABEL IS JUDGED. Exempting anything that is not `ubuntu-*`
# would switch the property off for `self-hosted` and for a matrix expression,
# which is the silent direction.
test_an_unclassified_runner_is_still_judged if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"odd": {"name": "odd", "runs-on": "self-hosted", "steps": [{"run": "mise run smoke"}]}},
	}
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "task run missing"
}

# A TASK NAMED OUTSIDE A `run:` SCALAR IS NOT SPEND, which is the reading the
# retired program reached for with an `awk` that emitted `run:` lines only. These
# files name tasks in `name:`, in `env:` and at length in YAML comments — often
# to explain why a task is ABSENT — and a gate that fires on its own
# documentation is one people delete.
#
# PARSING SUBSUMES THE HARDER HALF rather than this clause carrying it: a YAML
# comment does not survive into the document at all, so the false-positive class
# the shell program had to exclude by hand cannot arise here. What is left to
# assert is that the reading is bounded to `run:`, which is what this case pins.
test_a_task_named_outside_a_run_step_is_not_read_as_spend if {
	wf := {
		"on": {"pull_request": {"types": ["opened"]}},
		"jobs": {"ci": {
			"name": "ci",
			"runs-on": "ubuntu-latest",
			"env": {"NOTE": "mise run smoke is deliberately not run here"},
			"steps": [{"name": "mise run smoke is not this step", "run": "mise run lint"}],
		}},
	}
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	every f in found {
		f.verdict != "task run missing"
	}
}

test_a_job_missing_from_the_roster_is_refused if {
	wf := object.union(sound_workflow, {"jobs": {"extra": {"name": "extra", "runs-on": "ubuntu-latest", "steps": [{"run": "mise run lint"}]}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "job list missing"
	some s in f.subjects
	s.artifact == "extra"
}

# --- `manifest state unseen` (CLOUD-2588) --------------------------------------

test_an_env_value_forking_on_ci_is_refused if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"PROFILE": "{% if env.CI%}ci{% endif %}"})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "manifest state unseen"
}

test_a_task_env_value_forking_on_ci_is_refused if {
	m := object.union(sound_manifest, {"tasks": object.union(sound_manifest.tasks, {"probe": {"run": "true", "env": {"PROFILE": {"value": `{{ get_env(name="CI") }}`}}}})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "manifest state unseen"
}

# ANTI-VACUITY: a manifest that never reads `$CI` is not this rule's business.
test_a_manifest_reading_no_ci_is_clean if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "manifest state unseen"
	}
}

test_a_retiring_job_off_the_roster_is_accepted if {
	wf := object.union(sound_workflow, {"jobs": {"extra": {"name": "extra", "runs-on": "ubuntu-latest", "steps": [{"run": "mise run lint"}]}}})
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_RETIRING_CHECKS": "extra"})})
	docs := object.union(sound_input.tree.documents, {".github/workflows/ci.yml": wf, "mise.toml": m})
	tree := object.union(object.remove(sound_input.tree, ["documents"]), {"documents": docs})
	found := violation with input as {"tree": tree}
	every f in found {
		f.rule != "check list other"
	}
}

test_a_retiring_name_on_the_roster_is_refused if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_RETIRING_CHECKS": "final"})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "check list duplicate"
	some s in f.subjects
	s.artifact == "final"
}

test_a_retiring_name_naming_no_job_is_refused if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_RETIRING_CHECKS": "ghost"})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "check name stale"
	some s in f.subjects
	s.artifact == "ghost"
}

test_a_roster_name_matching_no_job_is_refused if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_REQUIRED_CHECKS": "ci,final,ghost"})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "check name unknown"
	some s in f.subjects
	s.artifact == "ghost"
}

# A MATRIX LEG MATCHES ON ITS BASE NAME: the runner appends the leg in
# parentheses and no committed text can expand it.
test_a_matrix_leg_matches_on_its_base_name if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_REQUIRED_CHECKS": "ci (ubuntu-latest),final"})})
	found := violation with input as swap("mise.toml", m)
	every f in found {
		f.verdict != "check name unknown"
	}
}

test_a_release_config_that_does_not_open_a_draft_is_refused if {
	found := violation with input as swap("release-plz.toml", {"pr": {"pr_draft": false}})
	some f in found
	f.verdict == "release open early"
}

test_a_returned_dependabot_config_is_refused if {
	tree := object.union(sound_input.tree, {"tracked": ["mise.toml", ".github/dependabot.yml"]})
	found := violation with input as {"tree": tree}
	some f in found
	f.verdict == "config carry duplicate"
}

test_each_renovate_bound_missing_is_refused if {
	some key in ["draftPR", "rebaseWhen", "prConcurrentLimit", "minimumReleaseAge", "vulnerabilityAlerts"]
	found := violation with input as swap("renovate.json5", object.remove(sound_renovate, [key]))
	some f in found
	f.verdict == "bound declare missing"
	some s in f.subjects
	s.artifact == key
}

# REVERTING `rebaseWhen` TO `never` IS THE REGRESSION, not merely a missing key:
# a draft head grades nothing, so rebasing it is free, and a head nobody rebases
# goes behind the trunk where a fast-forward is arithmetically unavailable.
test_reverting_rebase_when_to_never_is_refused if {
	found := violation with input as swap("renovate.json5", object.union(sound_renovate, {"rebaseWhen": "never"}))
	some f in found
	f.verdict == "bound declare missing"
}

# ZERO IS UNLIMITED, so the bound and its own negation differ by one character.
test_a_zero_concurrent_limit_is_not_a_bound if {
	found := violation with input as swap("renovate.json5", object.union(sound_renovate, {"prConcurrentLimit": 0}))
	some f in found
	f.verdict == "bound declare missing"
}

test_a_top_level_commit_type_does_not_satisfy_the_scoped_one if {
	stripped := object.remove(sound_renovate, ["packageRules"])
	found := violation with input as swap("renovate.json5", object.union(stripped, {"semanticCommitType": "ci"}))
	some f in found
	f.verdict == "commit name unnamed"
}

test_an_unserved_ecosystem_is_refused_and_named if {
	found := violation with input as swap("renovate.json5", object.union(sound_renovate, {"enabledManagers": ["cargo", "github-actions"]}))
	some f in found
	f.verdict == "manifest cover missing"
	some s in f.subjects
	s.artifact == "mise"
}

test_a_fanin_outside_the_roster_is_refused if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_FANIN_CHECK": "nowhere"})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "job require missing"
}

# CLOUD-2317: the fan-in skipped on a draft, the shape d11b89f reached `main`
# through, and the fan-in with no condition, which skips when a need fails.
# REPLACED, never merged: `object.union` merges nested objects, so a removed `if`
# would come back from the sound fixture underneath it.
fan_in_as(job) := object.union(
	object.remove(sound_workflow, ["jobs"]),
	{"jobs": object.union(object.remove(sound_workflow.jobs, ["final"]), {"final": job})},
)

test_a_fan_in_skipped_on_a_draft_is_refused if {
	job := object.union(sound_workflow.jobs.final, {"if": "${{ always() && github.event.pull_request.draft == false }}"})
	found := violation with input as swap(".github/workflows/ci.yml", fan_in_as(job))
	some f in found
	f.verdict == "job skip loose"
}

test_a_fan_in_with_no_condition_is_refused if {
	job := object.remove(sound_workflow.jobs.final, ["if"])
	found := violation with input as swap(".github/workflows/ci.yml", fan_in_as(job))
	some f in found
	f.verdict == "job skip loose"
}

test_a_fan_in_that_always_runs_is_clean if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "job skip loose"
	}
}

test_a_fanin_workflow_declaring_no_such_job_is_refused if {
	m := object.union(sound_manifest, {"env": object.union(sound_manifest.env, {"CI_FANIN_WORKFLOW": ".github/workflows/other.yml"})})
	found := violation with input as swap("mise.toml", m)
	some f in found
	f.verdict == "workflow declare empty"
}

# A SITE THAT RESTATES THE PATH RATHER THAN READING THE DECLARATION. The literal
# still reaches the abandon, so nothing observable breaks until somebody moves the
# fan-in — which is why this is a gate and not a review note.
#
# It also covers the sibling-variable defect that shipped on this branch: reading
# `CI_FANIN_CHECK` here compiles, runs, and cancels the fan-in's own run, and this
# fixture is what a version doing that looks like.
test_an_abandon_that_restates_the_path_is_refused if {
	lines := object.union(sound_input.tree.lines, {"crates/batten/src/lib.rs": [
		"let fanin = String::from(\".github/workflows/ci.yml\");",
		"let report = land::abandon(&repo, &sha, &fanin);",
	]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": lines})}
	some f in found
	f.verdict == "job declare duplicate"
}

# THE ANTI-VACUITY TERM. Every other fan-in clause makes the abandon SAFE; none
# of them notices it is never called.
test_a_lander_that_never_abandons_is_refused if {
	lines := object.union(sound_input.tree.lines, {"crates/batten/src/lib.rs": ["let fanin = land::FanIn::from_workflow_path(", "    std::env::var(\"CI_FANIN_WORKFLOW\").unwrap_or_default(),", ");"]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": lines})}
	some f in found
	f.verdict == "job reach dead"
}

# THE CLASS REVIEW OF #848 NAMED, AND THE ONE THIS ROW COULD NOT SEE. The two
# fan-in clauses were INDEPENDENT line questions over one file, so a read of the
# declaration anywhere — a comment, a doc block, an unrelated helper thousands of
# lines away — plus a call handed the WRONG value satisfied both and the module
# reported clean. The header above records the engine doing exactly that for the
# whole of the branch that wrote this rule, so the rule could not catch its own
# subject.
#
# The fixture passes the OLD spelling and fails the new one: `land::abandon` is
# reached, `CI_FANIN_WORKFLOW` appears, and the constructor is handed a different
# variable entirely.
test_a_declaration_read_far_from_the_constructor_is_refused if {
	lines := object.union(sound_input.tree.lines, {"crates/batten/src/lib.rs": [
		"// the fan-in is declared as CI_FANIN_WORKFLOW in the manifest",
		"fn unrelated() -> String {",
		"    std::env::var(\"CI_FANIN_WORKFLOW\").unwrap_or_default()",
		"}",
		"",
		"let fanin = land::FanIn::from_workflow_path(",
		"    std::env::var(\"CI_FANIN_CHECK\").unwrap_or_default(),",
		");",
		"let report = land::abandon(&repo, &sha, &fanin);",
	]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": lines})}
	some f in found
	f.verdict == "job declare duplicate"
}

# THE WINDOW IS THREE LINES RATHER THAN ONE, DELIBERATELY. Pinning rustfmt's
# current rendering would make a reflow silence the gate, which is strictly worse
# than the duplication the binding exists to stop — so the collapsed spelling has
# to pass, and this is the case that says so.
test_the_constructor_and_its_declaration_may_sit_on_one_line if {
	lines := object.union(sound_input.tree.lines, {"crates/batten/src/lib.rs": [
		"let fanin = land::FanIn::from_workflow_path(std::env::var(\"CI_FANIN_WORKFLOW\").unwrap_or_default());",
		"let report = land::abandon(&repo, &sha, &fanin);",
	]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": lines})}
	every f in found {
		f.verdict != "job declare duplicate"
	}
}

test_a_job_that_starts_without_asking_the_lease_is_refused if {
	wf := object.union(sound_workflow, {"jobs": {"ci": {
		"name": "ci",
		"runs-on": "ubuntu-latest",
		"steps": [{"run": "mise run lint"}],
	}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "lease guard absent"
	some sub in f.subjects
	sub.artifact == "ci"
}

# THE PRECONDITION MUST BE FIRST. A job that installs a toolchain and then asks
# permission has already spent most of what asking was meant to save.
test_a_lease_step_that_is_not_first_is_refused if {
	wf := object.union(sound_workflow, {"jobs": {"ci": {
		"name": "ci",
		"runs-on": "ubuntu-latest",
		"steps": [{"run": "install"}, lease_first],
	}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "lease guard absent"
}

# --- a cached path holds still across a rebase --------------------------------

# The landed defect, as a case: an interpolated path moves the entry's VERSION,
# so the entry a previous run saved cannot be found however the key is spelled.
test_a_cached_path_carrying_an_expression_is_refused if {
	wf := object.union(sound_workflow, {"jobs": {"perf": {
		"name": "perf",
		"runs-on": "ubuntu-latest",
		"steps": [lease_first, {
			"uses": "actions/cache@v6.1.0",
			"with": {"path": "target/perf/base-${{ steps.base.outputs.sha }}", "key": "perf-base"},
		}],
	}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "path reach dead"
	some sub in f.subjects
	sub.artifact == "perf"
}

# THE KEY IS NOT THE SUBJECT, and this is the case that says so. An expression in
# a key is how one entry is told from another, so a predicate that fired here
# would refuse a working shape along with the defect.
test_an_expression_in_the_key_alone_is_clean if {
	wf := object.union(sound_workflow, {"jobs": {"perf": {
		"name": "perf",
		"runs-on": "ubuntu-latest",
		"steps": [lease_first, {
			"uses": "actions/cache@v6.1.0",
			"with": {"path": "target/perf/base-seed", "key": "perf-base-${{ steps.base.outputs.sha }}"},
		}],
	}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	every f in found {
		f.verdict != "path reach dead"
	}
}

# THE SUB-ACTION SPELLING IS THE SAME DEFECT, and this is the case that keeps the
# predicate from going dead the moment a job splits restore from save. CLOUD-1342
# does exactly that split, so without this arm the rule would load clean and
# reach nothing in the repository it is registered against.
test_a_restore_only_step_carrying_an_expression_is_refused if {
	wf := object.union(sound_workflow, {"jobs": {"perf": {
		"name": "perf",
		"runs-on": "ubuntu-latest",
		"steps": [lease_first, {
			"uses": "actions/cache/restore@v6.1.0",
			"with": {"path": "target/perf/base-${{ steps.base.outputs.sha }}", "key": "perf-base"},
		}],
	}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	some f in found
	f.verdict == "path reach dead"
}

# A STEP THAT IS NOT THIS ACTION IS NOT THIS RULE'S BUSINESS. `rust-cache` takes
# no `path` at all, and a rule reading every step's `with.path` would judge an
# upload or a checkout on a question that does not apply to it.
test_another_action_interpolating_a_path_is_not_judged if {
	wf := object.union(sound_workflow, {"jobs": {"perf": {
		"name": "perf",
		"runs-on": "ubuntu-latest",
		"steps": [lease_first, {
			"uses": "actions/upload-artifact@v4",
			"with": {"path": "out/${{ github.run_id }}"},
		}],
	}}})
	found := violation with input as swap(".github/workflows/ci.yml", wf)
	every f in found {
		f.verdict != "path reach dead"
	}
}

# THE SOUND TREE IS SILENT, which is the arm that keeps the rule from being one
# that fires on everything and therefore decides nothing.
test_a_sound_tree_has_no_varying_cache_path if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "path reach dead"
	}
}

# A FAN-IN IS EXEMPT, and for a reason rather than by name: it cannot start
# before its dependencies are terminal, so it can never spend ahead of the
# cancellation.
test_a_job_that_waits_on_another_is_not_asked_for_the_lease if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "lease guard absent"
	}
}

# COUNTED, NOT SEARCHED FOR ABSENCE: the two forms differ only by a suffix, so a
# file carrying both would pass a bare search.
test_a_precondition_invoked_without_the_tolerant_suffix_is_refused if {
	lines := object.union(sound_input.tree.lines, {".github/workflows/ci.yml": [
		"          \"$RUNNER_TEMP/batten-bin/batten\" lease guard \\",
		"            \"$LEASE_HEAD_SHA\" \"$LEASE_HEAD_REF\" \"$LEASE_RUN_ID\"",
	]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": lines})}
	some f in found
	f.verdict == "lease guard unsafe"
}

# THE MIRROR, and it is what keeps the case above from passing over a clause that
# refuses everything: the same invocation WITH its tolerance is silent.
test_a_precondition_carrying_the_tolerant_suffix_is_admitted if {
	lines := object.union(sound_input.tree.lines, {".github/workflows/ci.yml": [
		"          \"$RUNNER_TEMP/batten-bin/batten\" lease guard \\",
		"            \"$LEASE_HEAD_SHA\" \"$LEASE_HEAD_REF\" \"$LEASE_RUN_ID\" || exit 0",
	]})
	found := violation with input as {"tree": object.union(sound_input.tree, {"lines": lines})}
	every f in found {
		f.verdict != "lease guard unsafe"
	}
}

test_a_workflow_reading_check_runs_without_the_one_predicate_is_refused if {
	wf := object.union(sound_lander, {"jobs": {"land": {"steps": [{"run": "gh api /check-runs | jq ."}]}}})
	found := violation with input as swap(".github/workflows/land.yml", wf)
	some f in found
	f.verdict == "check grade twice"
}

test_a_workflow_deciding_through_the_one_predicate_passes if {
	wf := object.union(sound_lander, {"jobs": {"land": {"steps": [{"run": "gh api /check-runs && mise run checks-green"}]}}})
	found := violation with input as swap(".github/workflows/land.yml", wf)
	every f in found {
		f.verdict != "check grade twice"
	}
}

# A WORKFLOW THAT NEVER READS CHECK STATUS is not asked for the predicate.
test_a_workflow_that_reads_no_check_status_is_not_asked if {
	found := violation with input as sound_input
	every f in found {
		f.verdict != "check grade twice"
	}
}

test_a_bot_prefix_with_no_watcher_is_refused if {
	wf := object.union(sound_lander, {"on": {"workflow_run": {"branches": ["release-plz-**"]}}})
	found := violation with input as swap(".github/workflows/land.yml", wf)
	some f in found
	f.verdict == "branch watch missing"
	some sub in f.subjects
	sub.artifact == "renovate/"
}

# THE PREFIX IS READ FROM THE CONFIG THAT OWNS IT, never assumed.
test_an_overridden_prefix_is_read_from_its_own_config if {
	docs := object.union(sound_input.tree.documents, {
		"renovate.json5": object.union(sound_renovate, {"branchPrefix": "bot/"}),
		".github/workflows/land.yml": object.union(sound_lander, {"on": {"workflow_run": {"branches": ["bot/**", "release-plz-**"]}}}),
	})
	found := violation with input as {"tree": object.union(sound_input.tree, {"documents": docs})}
	every f in found {
		f.verdict != "branch watch missing"
	}
}

# A LANE WHOSE CONFIG IS ABSENT IS NOT ASKED FOR A WATCHER: no release config
# means no release pull requests to land.
# `object.union` is a DEEP merge, so a document "removed" by unioning a smaller
# map straight back over the tree is not removed at all. Built by replacing the
# `documents` key wholesale for that reason — the same trap that made two
# fixtures in the sibling preset silently identical to the clean one.
test_a_lane_with_no_config_is_not_asked_for_a_watcher if {
	lander := {"on": {"workflow_run": {"branches": ["renovate/**"]}}, "jobs": {"land": {"steps": [{"run": "mise run land"}]}}}
	docs := object.union(
		object.remove(sound_input.tree.documents, ["release-plz.toml", ".github/workflows/land.yml"]),
		{".github/workflows/land.yml": lander},
	)
	tree := object.union(object.remove(sound_input.tree, ["documents"]), {"documents": docs})
	found := violation with input as {"tree": tree}
	every f in found {
		f.verdict != "branch watch missing"
	}
}

# NOT-APPLICABLE, NEVER A VACUOUS PASS PRETENDING TO BE A VERDICT.
test_a_tree_with_no_verify_task_is_not_this_rules_business if {
	found := violation with input as {"tree": {"documents": {}, "lines": {}, "tracked": [], "missing": {}}}
	count(found) == 0
}

# COULD NOT LOOK STAYS LOUD, and is spelled differently from not-applicable.
test_an_unreadable_workflow_is_loud if {
	found := violation with input as {"tree": {
		"documents": {},
		"lines": {},
		"tracked": [],
		"missing": {".github/workflows/ci.yml": "absent"},
	}}
	some f in found
	f.verdict == "workflow read unread"
}
