#!/usr/bin/env bash
# Built by gix-testtools (AU11); read by
# git::tests::a_note_written_in_process_is_the_tree_git_writes. One commit, and
# with $1 = note, real git's note $2 on it under refs/notes/perf: the oracle
# the in-process writer (`append_note`) is held to.
set -eu -o pipefail

git init -q -b main
git config user.name fixture
git config user.email fixture@example.invalid
echo base >base.txt
git add base.txt
git commit -q -m base
if [[ "$1" = note ]]; then
	git notes --ref=perf add -m "$2" HEAD
fi
