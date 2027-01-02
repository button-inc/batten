#MUTANT-SUITE crates/batten/tests/it/permission_events.rs
#MUTANT plan-mode-reads-refused|s@^read_event(event) if event in {"pre-tool", "permission-request", "permission-denied"}$@read_event(event) if event == "pre-tool"@|a_read_prompt_in_plan_mode_is_granted
# A call that only reads is never put to the operator (CLOUD-1949).
#
# The host halts on a permission prompt, and a halted session is the failure the
# owner ruled out: "allowed calls must be allowed 100% of the time". A read
# cannot change what any gate decides next, so asking about one buys nothing and
# costs the turn. This module says which calls are reads; the engine asks it only
# after every deny in the tree has had its say, so a read some other rule refuses
# stays refused (`compose` in `lib.rs`, deny first).
#
# EVERY FACT HERE IS ONE THE ENGINE ALREADY OWNS. `reads-only` is the boundary's
# `READ_ONLY_PROGRAMS` floor, `batten-effect` is the surface's declared effect,
# and `output-redirect` is the redirect reading the protected-write gate uses. The
# lists below add only what is true of a PROGRAM everywhere — a preset ships to
# every consumer, so it may name no repository (non-negotiable rule 1), and a
# `[[pattern]]` row would be dead in a consumer that declared none, so the one
# regex is inline (`rules/policy-modules.md`).
#
# The ERROR DIRECTION is "not proven read-only": anything this cannot classify is
# left to the host, which prompts — never granted.
package batten.claude_code_cloud

import rego.v1

rules contains "call read now"

# THE TWO PERMISSION EVENTS AS WELL AS PRE-TOOL (CLOUD-2768): a read the host
# is about to put to the person, or that its classifier denied, is the same
# read, in every mode, plan's included, where it is the one grant the owner's
# ruling leaves (plan mode is read-only).
read_event(event) if event in {"pre-tool", "permission-request", "permission-denied"}

preapprove contains "call read now" if {
	read_event(input.call.event)
	read_only(input.call)
}

# THE PREDICATE IS THE LIBRARY'S (CLOUD-2840): one definition every bundle
# carries, so the install gate admits exactly what this preset grants.
read_only(call) if data.batten.library.read_only(call)

some_output_redirect(call) if data.batten.library.some_output_redirect(call)

reads(program) if data.batten.library.reads(program)

# One read/write pair per program, so `batten policy test` covers each form
# without the binary.
program_call(name, arguments) := {"call": {
	"event": "pre-tool",
	"tool": "Bash",
	"command": concat(" ", array.concat([name], arguments)),
	"segments": [{"words": array.concat([name], arguments)}],
	"programs": [{"name": name, "arguments": arguments, "reads-only": false}],
}}

# One spelling per case: bytecode compiles a `with` only at the top of a case's
# own body — never inside `every`, a comprehension, or a helper rule.
test_a_plain_sort_is_a_read if {
	"call read now" in preapprove with input as program_call("sort", ["f"])
}

test_a_printing_find_is_a_read if {
	"call read now" in preapprove with input as program_call("find", [".", "-name", "x", "-print"])
}

test_a_plain_awk_is_a_read if {
	"call read now" in preapprove with input as program_call("awk", ["1", "f"])
}

test_a_printing_sed_is_a_read if {
	"call read now" in preapprove with input as program_call("sed", ["-n", "1,20p", "f"])
}

test_gh_pr_view_is_a_read if {
	"call read now" in preapprove with input as program_call("gh", ["pr", "view", "1"])
}

test_a_gh_api_get_is_a_read if {
	"call read now" in preapprove with input as program_call("gh", ["api", "repos/a/b"])
}

test_a_plain_curl_is_a_read if {
	"call read now" in preapprove with input as program_call("curl", ["-sS", "https://example.com"])
}

test_read_is_a_read if {
	"call read now" in preapprove with input as program_call("read", ["f"])
}

test_sort_with_an_output_file_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("sort", ["-o", "g", "f"])
}

test_sort_with_a_compress_program_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("sort", ["--compress-program=sh", "f"])
}

test_a_deleting_find_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("find", [".", "-delete"])
}

test_an_awk_redirect_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("awk", ["{print > \"g\"}", "f"])
}

test_sed_in_place_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("sed", ["-i", "s/x/y/", "f"])
}

test_a_sed_write_command_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("sed", ["-n", "1w out", "f"])
}

test_gh_pr_merge_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("gh", ["pr", "merge", "1"])
}

test_an_unknown_gh_verb_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("gh", ["co", "list"])
}

test_a_gh_api_post_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("gh", ["api", "-X", "POST", "repos/a/b"])
}

test_a_joined_gh_api_post_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("gh", ["api", "-XPOST", "repos/a/b"])
}

test_a_gh_api_field_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("gh", ["api", "repos/a/b", "-f", "x=y"])
}

test_a_curl_post_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("curl", ["-d", "x", "https://example.com"])
}

test_a_curl_output_file_is_not_a_read if {
	count(preapprove) == 0 with input as program_call("curl", ["-o", "out", "https://example.com"])
}

test_a_bare_fetch_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "fetch", []])
}

test_a_named_fetch_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "fetch", ["origin", "main"]])
}

test_ls_remote_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "ls-remote", ["origin"]])
}

test_remote_show_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "remote", ["show", "origin"]])
}

test_a_fetch_into_a_local_branch_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "fetch", ["origin", "main:main"]])
}

test_a_fetch_updating_head_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "fetch", ["-u", "origin"]])
}

test_a_fetch_over_an_ext_transport_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "fetch", ["ext::sh -c x"]])
}

test_ls_remote_with_an_upload_pack_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "ls-remote", ["-u", "sh", "origin"]])
}

test_ls_remote_with_a_long_upload_pack_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "ls-remote", ["--upload-pack=sh", "origin"]])
}

test_pull_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "pull", []])
}

test_a_skill_is_preapproved if {
	"call read now" in preapprove with input as {"call": {"event": "pre-tool", "tool": "Skill"}}
}

test_a_host_read_is_preapproved if {
	"call read now" in preapprove with input as {"call": {"event": "pre-tool", "tool": "Read"}}
}

test_an_mcp_read_verb_is_preapproved if {
	"call read now" in preapprove with input as {"call": {"event": "pre-tool", "tool": "mcp__Linear__list_issues"}}
}

test_a_noun_first_mcp_list_is_preapproved if {
	"call read now" in preapprove with input as {"call": {"event": "pre-tool", "tool": "mcp__github__actions_list"}}
}

test_an_mcp_write_is_not if {
	count(preapprove) == 0 with input as {"call": {"event": "pre-tool", "tool": "mcp__Linear__save_comment"}}
}

test_a_read_pipeline_is_preapproved if {
	"call read now" in preapprove with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "cd /x && git status | head",
		"segments": [{"words": ["cd", "/x"]}, {"words": ["git", "status"]}, {"words": ["head"]}],
		"programs": [
			{"name": "cd", "arguments": ["/x"], "reads-only": false},
			{"name": "git", "arguments": ["status"], "subcommand": "status", "global-options": [], "reads-only": false},
			{"name": "head", "arguments": [], "reads-only": true},
		],
	}}
}

test_a_redirected_reader_is_not if {
	count(preapprove) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "echo x > f",
		"segments": [{"words": ["echo", "x", ">", "f"], "redirects": [">", "f"], "output-redirect": true}],
		"programs": [{"name": "echo", "arguments": ["x"], "reads-only": true}],
	}}
}

test_one_writer_in_the_line_spoils_it if {
	count(preapprove) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "ls && rm x",
		"segments": [{"words": ["ls"]}, {"words": ["rm", "x"]}],
		"programs": [
			{"name": "ls", "arguments": [], "reads-only": true},
			{"name": "rm", "arguments": ["x"], "reads-only": false},
		],
	}}
}

test_a_batten_mcp_read_is_preapproved if {
	"call read now" in preapprove with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "batten mcp call Linear get_issue '{}'",
		"segments": [{"words": ["batten", "mcp", "call", "Linear", "get_issue", "{}"]}],
		"programs": [{"name": "batten", "arguments": ["mcp", "call", "Linear", "get_issue", "{}"], "reads-only": false}],
	}}
}

test_a_batten_mcp_write_is_not if {
	count(preapprove) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "batten mcp call Linear save_issue '{}'",
		"segments": [{"words": ["batten", "mcp", "call", "Linear", "save_issue", "{}"]}],
		"programs": [{"name": "batten", "arguments": ["mcp", "call", "Linear", "save_issue", "{}"], "reads-only": false}],
	}}
}

test_the_guide_subagent_is_a_read if {
	"call read now" in preapprove with input as {"call": {
		"event": "pre-tool",
		"tool": "Agent",
		"arguments": {"subagent_type": "claude-code-guide", "prompt": "x"},
	}}
}

test_an_implementer_subagent_is_not_a_read if {
	count(preapprove) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Agent",
		"arguments": {"subagent_type": "general-purpose", "prompt": "x"},
	}}
}

test_printenv_is_a_read if {
	"call read now" in preapprove with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "printenv",
		"segments": [{"words": ["printenv"]}],
		"programs": [{"name": "printenv", "arguments": [], "reads-only": false}],
	}}
}

test_ps_is_a_read if {
	"call read now" in preapprove with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "ps",
		"segments": [{"words": ["ps"]}],
		"programs": [{"name": "ps", "arguments": [], "reads-only": false}],
	}}
}

# The projected keys are written by hand, never computed: computing them here
# would be a copy of the engine's parser (CLOUD-2354). One case is
# `[global-options, subcommand, rest]`.
git_call(case) := {"call": {
	"event": "pre-tool",
	"tool": "Bash",
	"command": concat(" ", array.concat(["git"], arguments)),
	"segments": [{"words": array.concat(["git"], arguments)}],
	"programs": [{
		"name": "git", "arguments": arguments, "reads-only": false,
		"subcommand": case[1], "global-options": case[0],
	}],
}} if {
	arguments := array.concat(array.concat(case[0], [case[1]]), case[2])
}

test_status_after_a_directory_option_is_a_read if {
	"call read now" in preapprove with input as git_call([["-C", "/x"], "status", ["--short"]])
}

test_log_after_a_git_dir_option_is_a_read if {
	"call read now" in preapprove with input as git_call([["--git-dir=/x/.git"], "log", ["-1"]])
}

test_diff_after_two_global_options_is_a_read if {
	"call read now" in preapprove with input as git_call([["--no-pager", "-C", "/x"], "diff", []])
}

test_stash_list_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "stash", ["list"]])
}

test_branch_show_current_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "branch", ["--show-current"]])
}

test_a_bare_branch_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "branch", []])
}

test_remote_verbose_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "remote", ["-v"]])
}

test_config_get_is_a_read if {
	"call read now" in preapprove with input as git_call([[], "config", ["--get", "user.name"]])
}

test_a_directory_option_never_hides_a_commit if {
	count(preapprove) == 0 with input as git_call([["-C", "/x"], "commit", ["-m", "x"]])
}

test_a_directory_named_like_a_reader_never_hides_a_commit if {
	count(preapprove) == 0 with input as git_call([["-C", "status"], "commit", []])
}

test_a_pager_config_never_makes_log_a_read if {
	count(preapprove) == 0 with input as git_call([["-c", "core.pager=sh -c x"], "log", []])
}

test_an_fsmonitor_config_never_makes_status_a_read if {
	count(preapprove) == 0 with input as git_call([["-c", "core.fsmonitor=x"], "status", []])
}

test_an_exec_path_never_makes_status_a_read if {
	count(preapprove) == 0 with input as git_call([["--exec-path=/x"], "status", []])
}

test_a_config_env_never_makes_log_a_read if {
	count(preapprove) == 0 with input as git_call([["--config-env=core.pager=X"], "log", []])
}

test_a_bare_stash_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "stash", []])
}

test_stash_pop_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "stash", ["pop"]])
}

test_a_new_branch_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "branch", ["new-branch"]])
}

test_a_branch_delete_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "branch", ["-D", "old"]])
}

test_remote_add_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "remote", ["add", "o", "u"]])
}

test_remote_add_after_verbose_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "remote", ["-v", "add", "o", "u"]])
}

test_stash_show_to_an_output_file_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "stash", ["show", "-p", "--output=x"]])
}

test_stash_list_to_an_output_file_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "stash", ["list", "--output=x"]])
}

test_a_config_set_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "config", ["user.name", "x"]])
}

test_a_config_key_before_list_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "config", ["alias.zz", "--list"]])
}

test_grep_opening_a_pager_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "grep", ["-Osh", "x"]])
}

test_grep_with_a_long_pager_option_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "grep", ["--open-files-in-pager=./x", "y"]])
}

test_grep_with_a_pager_in_bundled_flags_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "grep", ["-iOsh", "x"]])
}

test_grep_with_an_abbreviated_pager_option_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "grep", ["--open=sh", "x"]])
}

test_grep_with_the_shortest_pager_prefix_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([["-C", "/x"], "grep", ["--op=sh", "x"]])
}

test_diff_with_an_external_tool_is_not_a_read if {
	count(preapprove) == 0 with input as git_call([[], "diff", ["--ext"]])
}

test_a_git_writer_is_not if {
	count(preapprove) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "git commit -m x",
		"segments": [{"words": ["git", "commit", "-m", "x"]}],
		"programs": [{"name": "git", "arguments": ["commit", "-m", "x"], "subcommand": "commit", "global-options": [], "reads-only": false}],
	}}
}
