#!/usr/bin/env bash
# The real side of the `common::git` fake's contract case
# (binary_spawn_ratchet FAKES: git_cli). Real git runs every `op` line below;
# the case reads the SAME lines out of this file and runs them through the
# fake, then compares the answers file and the refs. One list, two runners.
set -eu -o pipefail

export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_AUTHOR_DATE='2000-01-01 00:00:00 +0000'
export GIT_COMMITTER_DATE='2000-01-01 00:00:00 +0000'

op() {
	case "$1" in
	write) printf '%s\n' "$3" >"$2" ;;
	# A pipe no writer closes: nothing to git, whatever names it.
	pipe) mkfifo "$2" ;;
	unpipe) rm "$2" ;;
	at)
		# `at DIR op...`: the op runs in DIR, under the repository.
		local dir=$2
		shift 2
		(cd "${dir}" && op "$@")
		;;
	ask)
		shift
		if out=$(git "$@" 2>/dev/null); then
			printf 'ok %s\n' "$(printf '%s' "${out}" | tr '\n' '|')" >>"${answers}"
		else
			printf 'err\n' >>"${answers}"
		fi
		;;
	*) git "$@" ;;
	esac
}

mkdir repo && cd repo
answers="$(cd .. && pwd)/answers"
: >"${answers}"
# OPS-BEGIN
op init -q -b main
op write a one
op add a
op commit -q -m one
op branch side
op write b two
op add b
op commit -q -m two
op config core.flag yes
op ask rev-parse HEAD
op ask rev-parse side
op ask rev-parse --abbrev-ref HEAD
op ask log --format=%s
op ask config --type=bool core.flag
op ask merge-base --is-ancestor side main
op ask merge-base --is-ancestor main side
op ask status --porcelain
op ask ls-files
op write c three
op ask status --porcelain
op checkout -q side
op ask rev-parse --abbrev-ref HEAD
op ask ls-files
op write .gitignore ignored
op write ignored kept-out
op write d four
op pipe held
op add -A
op commit -q --allow-empty -m four
op commit -q --allow-empty -m empty
op ask ls-files
op ask log --format=%s
op ask status --porcelain
op write h seven
op add h
op commit -q -m seven
op revert --no-edit HEAD
op ask ls-files
op ask log --format=%s
op ask status --porcelain
op checkout -q --orphan alone
op ask symbolic-ref HEAD
op ask ls-files
op commit -q -m alone
op ask log --format=%s
op ask merge-base --is-ancestor side alone
op checkout -q side
op write e five
op add -N e
op ask ls-files
op ask ls-files --stage e
op ask status --porcelain
op ask diff --name-only
op ask diff --cached --name-only
op write f six
op ask ls-files --others --exclude-standard
op ask ls-files --others --exclude-standard -- f
op ask ls-files --others
op unpipe held
op tag v0
op tag -a -m note v1
op ask for-each-ref --sort=refname '--format=%(refname:short):%(creatordate:unix)' refs/tags
op add e
op commit -q -m five
op ask ls-files
op ask status --porcelain
op rm -q --cached --force e
op ask ls-files
op ask status --porcelain
op tag -a -m tip v2
op tag v3
op clone -q --no-local --depth 1 . deep
op at deep ask rev-parse --is-shallow-repository
op at deep ask log --format=%s
op at deep ask tag --list
# OPS-END
