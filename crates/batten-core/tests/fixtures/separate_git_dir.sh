#!/usr/bin/env bash
# Built by gix-testtools (CLOUD-3135); read by git::tests::a_separate_git_dir_layout_is_refused_not_mis_rooted.
set -eu -o pipefail

mkdir tree
git -C tree init -q --separate-git-dir "$PWD/gitdir"
