#!/usr/bin/env bash
# Built by gix-testtools (CLOUD-3135); read by git::tests::a_linked_worktree_is_remembered.
set -eu -o pipefail

git init -q -b main
git commit -q --allow-empty -m root
git worktree add -q linked -b side
