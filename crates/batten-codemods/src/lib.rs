//! The codemods this repository has run, kept as data recipes (#1276).
//!
//! Each migration is a TOML recipe under `recipes/`, written only in
//! `batten`'s codemod primitives and carrying its own decoy fixtures. A
//! `[[codemod]]` row in `batten.toml` names it; `batten doctor` reports a
//! recipe that would still rewrite a file, and `batten codemod run <name>`
//! applies it. The Rust-coded registry and its example driver are retired:
//! a recipe is data the shipped binary reads, so the move a consumer makes is
//! one call, and the tree a recipe already migrated is its regression test,
//! since running it again rewrites nothing.
//!
//! This crate is never released. What stays in Rust is [`fix`], which applies
//! the compiler's own suggestions and is no recipe, and [`arms`], which
//! applies clippy's for a `_` over an enum of ours.

pub mod arms;
pub mod fix;
