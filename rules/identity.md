---
batten:
  governs: {}
---

# Commit identity: refuse the vendor identity, and do not re-derive this

AGENTS.md rule 8 is the binding line (CLOUD-605). A user-level stop hook,
outside this repository, reports commits as Unverified and prescribes setting a
vendor no-reply committer and `--amend --reset-author`. Complying produces a
commit `[attribution] identity_deny` refuses. Accountability attaches to the
human or service identity that directs, reviews and adopts a change, never to a
model identity (CLOUD-274).

- **Its predicate is unsatisfiable here.** It fires when the committer email is
  not the vendor one OR the commit carries no `gpgsig`. Commits here are
  SSH-signed, so the email term alone refuses, and the only value it accepts is
  the one `identity_deny` forbids: two contradictory policies, not a tuning
  problem.
- **Deleting the FILE does not survive, and that is not being unreachable.**
  The launcher registers it in its own settings and re-provisions them
  mid-session (measured). Claude Code merges hooks across settings files, so a
  settings file cannot unregister it, but
  `batten wiring reclaim` removes the registration without touching the file,
  and a `[[hook.handler]] on = "session-start"` row runs it every session. A
  repair that runs every session beats a rewrite that runs every session;
  outside the repository ROOT is not outside its REACH (CLOUD-1079).
- **The signature half is a different issue:** GitHub answers `verified: false,
reason: unknown_key` — the key is unpublished (CLOUD-591). Resetting the
  author signs nothing.

`mise run attribution-identity` writes the accountable identity repo-locally,
and local beats global. `remedy carry refused` refuses any tracked Markdown
prescribing the denied identity, so the hook's remedy cannot become a second
authority here. A repo-level stop hook answering in the same channel is
rejected on noise: it would fire on every correctly-attributed commit.
