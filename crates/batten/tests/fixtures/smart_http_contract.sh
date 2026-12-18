#!/usr/bin/env bash
# The real side of the `common::smart_http` fake's contract case
# (binary_spawn_ratchet FAKES: smart_http). git's own server half answers each
# request here, over `real.git`; `origin.git` is left as it was for the fake.
# Every request's exact bytes and git's exact reply are saved side by side.
set -eu -o pipefail

export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_AUTHOR_DATE='2000-01-01 00:00:00 +0000'
export GIT_COMMITTER_DATE='2000-01-01 00:00:00 +0000'

git init -q -b main work
git -C work commit -q --allow-empty -m one
git -C work branch side
git -C work branch other
git -C work commit -q --allow-empty -m two
git clone -q --bare work origin.git
cp -R origin.git real.git

main=$(git -C real.git rev-parse refs/heads/main)
side=$(git -C real.git rev-parse refs/heads/side)
zero=0000000000000000000000000000000000000000

# A pkt-line carrying "$1" NUL "$2" (a first command and its capabilities).
first() { printf '%04x%s\0%s' $((${#1} + 1 + ${#2} + 4)) "$1" "$2"; }

git upload-pack --stateless-rpc --advertise-refs real.git >advertise-upload
git receive-pack --stateless-rpc --advertise-refs real.git >advertise-receive

# A compare-and-swap that holds: delete side, naming its current id.
{
	first "$side $zero refs/heads/side" "report-status"
	printf 0000
} >delete-current
git receive-pack --stateless-rpc real.git <delete-current >delete-current.reply

# One that does not: delete other (at one), naming main's id as its old value.
{
	first "$main $zero refs/heads/other" "report-status"
	printf 0000
} >delete-stale
git receive-pack --stateless-rpc real.git <delete-stale >delete-stale.reply

# The branch HEAD names: git refuses the deletion whatever the old value says.
{
	first "$main $zero refs/heads/main" "report-status"
	printf 0000
} >delete-head
git receive-pack --stateless-rpc real.git <delete-head >delete-head.reply

printf '%s\n' "$main" >main.id
