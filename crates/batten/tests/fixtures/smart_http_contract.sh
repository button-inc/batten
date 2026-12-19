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

# A REAL pre-receive hook (AU12): it declines a push whose new tree holds a
# blob containing the value `hooks/pre-receive-refuses` names, which is the
# refusal the fake declares in process. Both stores carry the same needle.
printf 'forbidden-row' >real.git/hooks/pre-receive-refuses
cp real.git/hooks/pre-receive-refuses origin.git/hooks/pre-receive-refuses
cat >real.git/hooks/pre-receive <<'HOOK'
#!/usr/bin/env bash
needle=$(cat hooks/pre-receive-refuses)
while read -r _ new _; do
	if git grep -q -F "$needle" "$new" --; then
		echo 'rejected: a row this store refuses' >&2
		exit 1
	fi
done
HOOK
chmod +x real.git/hooks/pre-receive

# One push the hook lets through and one it declines, each with its pack.
push() {
	printf '%s\n' "$2" >"work/$1.txt"
	git -C work add "$1.txt"
	git -C work commit -q -m "$1"
	new=$(git -C work rev-parse HEAD)
	git -C work reset -q --hard "$main"
	{
		first "$zero $new refs/heads/$1" "report-status"
		printf 0000
		printf '%s\n^%s\n' "$new" "$main" | git -C work pack-objects -q --revs --stdout
	} >"push-$1"
	git receive-pack --stateless-rpc real.git <"push-$1" >"push-$1.reply" 2>/dev/null
}
push allowed 'an ordinary row'
push declined 'holds forbidden-row inside'
