#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::a_shallow_boundary_ends_the_first_parent_walk.
set -eu -o pipefail

git init -q source
(cd source && git commit -q --allow-empty -m one && git commit -q --allow-empty -m two)
git clone -q --depth 1 "file://$PWD/source" shallow
