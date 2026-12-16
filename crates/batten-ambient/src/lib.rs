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
//! - [`lock_wait`]: the one blocking file lock, always raced against a stop.
//! - [`stop`]: kill points, armed in process or across a process boundary.

pub mod clock;
pub mod host;
pub mod lock_wait;
pub mod process;
pub mod stop;
pub mod thread;
