#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::a_repo_local_config_write_replaces_an_existing_value.
set -eu -o pipefail

git init -q
git config --local user.name Vendorbot
