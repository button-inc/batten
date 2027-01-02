#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::a_linked_worktree_resolves_to_the_main_repository_root.
set -eu -o pipefail

git init -q
git commit -q --allow-empty -m "chore: init"
git worktree add -q --detach wt/agent HEAD
mkdir -p wt/agent/nested
