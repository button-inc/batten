#!/usr/bin/env bash
# Built by gix-testtools (CLOUD-3135); read by git::tests::a_linked_worktrees_own_directory_answers_its_directory_rule.
set -eu -o pipefail

git init -q -b main
echo "/made/here/" >.gitignore
git add .gitignore
git commit -q -m root
git worktree add -q linked -b side
