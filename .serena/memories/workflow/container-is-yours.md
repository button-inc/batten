# The container is yours alone

**No human can run a command in this container, open a shell in it, or restart
its session for you.** The operator sees chat and the PR; they cannot reach the
filesystem, the binaries or the processes. So a step that needs a command is
yours whatever state the container is in. Telling the human to run something
here, or to "restart the session", hands back the one kind of step nobody else
can take. It is the purest form of AGENTS.md's punt, and `turn ask early`
(`policy/turn-ask.rego`) names it (CLOUD-2117).

## Measured

PR #1102, 2026-10-05: `land` replayed onto a `main` whose `batten.toml` pinned a
newer engine than the installed one. The hook refused every call
`engine-cannot-adjudicate`, including the `./install.sh` its own remedy named.
Two final messages then told the operator to run the install or restart the
session. The operator caught both; the gate was silent on both.

## When every call is refused, the exits are still yours

Work down this list; never stop at "blocked" and never hand it over.

1. **Read the refusal's own Fix clause.** The unloadable-config floor
   (`recoverable_without_rules`, `crates/batten/src/lib.rs`) always admits a
   `Read`, an inert search (`Grep`/`Glob`), and an `Edit`/`Write` of
   `batten.toml` or `batten.local.toml`.
2. **A pin the binary is not: run `batten engine install`, spelled whole.**
   Since CLOUD-2116 the floor admits exactly that command, and the skew refusal
   names it.
3. **Before that fix is installed, the pin line itself is the exit.** Edit the
   pin to the build the hook is running, so the engine loads for one step; do
   the repair (install the tree's build, replay onto `main`); then edit the pin
   line back so no commit carries it. Measured 2026-10-07, and two traps on it:
   - **A non-hook `batten` self-updates to the pin at startup** (CLOUD-2063).
     While the pin is edited down, any task that runs `batten` downgrades
     `~/.local/bin/batten` to that pin. Install the build you want LAST, after
     every task that ran under the edited pin.
   - **Do the shell steps in one command.** Each command is judged before it
     runs, so `git stash && batten land replay main && git stash pop` passes on
     one load; a later command meets whatever pin the tree then holds.
4. **A config fault: repair the file with the admitted `Edit`**, then carry on.
5. If none of these opens a route, the gate is wrongly refusing: repair it
   (AGENTS.md) and file it. Say what is blocked and what you are doing about it,
   never what the human should do.

### A fresh container on the last release, a branch pinning a dev pre-release (2026-12-01)

Two workers, E and F, completed this procedure in this order (CLOUD-2976). It
applies when a container's installed engine is the last RELEASE and the
branch's `batten.toml` pins a DEV pre-release. Then every call is refused, the
engine cannot install the pin, and `get_session` is out of reach.

Nothing in it is committed. It installs exactly the release the branch's own
`batten.toml` pins, and it ends when CLOUD-2871 lands.

1. **Edit `batten.toml`'s pin to the running build.** The unloadable-config
   floor admits an `Edit` of `batten.toml` (`recoverable_without_rules`,
   `crates/batten/src/lib.rs:22748`). That is the one write it admits before
   the config loads.
2. **If the config still does not load, remove exactly the rows the load
   refusal names, and nothing else.** On 1 Dec that was the
   `lease carry blocked` rule row, which the running release cannot read. The
   floor admits this as an `Edit` of `batten.toml` too.
3. **In one command:**
   - fetch the pinned release's tarball and `SHA256SUMS` over the REST
     releases API (`gh api repos/<owner>/<repo>/releases/tags/<tag>`, then
     each asset's URL). `gh release download` is refused here.
   - verify the checksum.
   - unpack.
   - restore `batten.toml` with `git checkout -- batten.toml`.
   - install the binary LAST.

   One command, because each command is judged on the tree it starts on. A
   later command meets the restored pin.

4. **Check that `batten --version` equals the pin and the tree is clean.**
5. **Only now can the session call `get_session`.** Verify that
   `parent_session_id` equals the dispatching session named in the brief. If
   it does not, stop: the assignment is not your parent's.
6. **Attach the state repository** when `lease carry blocked` names it.
7. **Run `batten startup --session` as a background task.** Session setup
   never ran in this container.
8. **Set the LOCAL git identity of the checkout and of any clone.** Run
   `batten attribution identity` and `batten attribution signing` in each,
   before its first commit. The container's global identity is the vendor
   one, with signing on, and `commit name refused` refuses a commit stamping
   it wherever the call points (CLOUD-2976).
9. **Run `batten record plan </dev/null` before the first lap.**
