#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::a_rebased_away_head_is_one_the_branch_once_held.
set -eu -o pipefail

git init -q -b topic
git commit -q --allow-empty -m "chore: a"
base=$(git rev-parse HEAD)
git commit -q --allow-empty -m "chore: b"
git tag replaced
git reset -q --hard "$base"
git commit -q --allow-empty -m "chore: b again"
git checkout -q --detach "$base"
git commit -q --allow-empty -m "chore: elsewhere"
git tag foreign
git checkout -q topic
