//! The one crate that may name ambient authority (CLOUD-3135).
//!
//! A child process, the host environment and an OS thread are each a door out
//! of the process under test, and a door written anywhere is a test that
//! cannot fake it and a gate that cannot see it. So every other crate inherits
//! the workspace's `forbid` on clippy's `disallowed_types` and
//! `disallowed_methods`, which no `#[expect]` lowers, and this crate is where
//! the doors are: one per kind, each closed over what it may reach.
//!
//! - [`process`]: a child is one of the [`process::Program`]s, never a
//!   program named at the call. A spawn of `cat`, `sh` or `git` cannot be
//!   written, because no variant names one.
//! - [`host`]: the environment, read through the scope a test can set.
//! - [`thread`]: the one CPU fan-out; a wait is a compio task, never a thread.
//! - [`clock`]: the one timer; every timed wait is its pause or bound.
//! - [`lock`]: the one blocking file lock, only ever raced.
//! - [`runtime`]: the one completion runtime and its shared blocking pool.
//! - [`lock_wait`]: the one way to wait for an advisory lock, hang-up raced.
//! - [`stop`]: the engine's named stop points, a conformance case's seam.
//! - [`stdio`]: the process's stdin, stdout and stderr, every write offered
//!   first to an in-process caller's collector.
//!
//! DOORS ONLY, AND NO INTERNAL CRATE BELOW IT (`crate-allow-batten-ambient`):
//! a leaf every crate depends on must stay small and stable, or that
//! dependency becomes coupling. Logic that uses a door lives beside its
//! callers.

pub mod clock;
pub mod exit;
pub mod host;
pub mod lock;
pub mod lock_wait;
pub mod process;
pub mod reactor;
pub mod runtime;
pub mod stdio;
pub mod stop;
pub mod stops;
pub mod thread;
