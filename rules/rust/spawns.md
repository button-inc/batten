---
batten:
  governs:
    types: [rust, toml]
    paths: ["crates/**/src/**", "clippy.toml"]
---

# Rust spawns: on a deny, resolve names — never grep

`clippy::disallowed_types` refuses `std::process::Command`, and each site
carries its verdict in the `#[expect(..., reason = "...")]` on the line it
describes. There is no census table: `#[expect]` rather than `#[allow]` means a
deleted spawn with a stale annotation is red too, so the inventory self-cleans
in both directions (CLOUD-743). **A new spawn is refused**: `spawn add other`
denies any escape added under `crates/batten/src` against `origin/main`, with no
override route. The annotation records why an EXISTING site stays; it never
admits one. A spawn the crate can replace in process is a defect, not an
inventory row (CLOUD-2255 removed `sed` and `git` from the mutation runner).

**On a deny, find the related sites with Serena's `find_referencing_symbols`
over `std::process::Command` — not `grep`.** rust-analyzer does true name
resolution; a string scan does not. `surface.rs` imports `clap::Command` bare,
so the token names two types in this crate: `grep` counted 14 sites, a
syntax-only matcher 11, and neither is the answer. Which instrument answers
which whole-tree question is `rules/scanning.md`.
