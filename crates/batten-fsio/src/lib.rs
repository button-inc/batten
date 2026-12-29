//! Every filesystem read this crate makes, in one place (CLOUD-2692).
//!
//! # Why one module
//!
//! The crate is a heavy reader, and it read 385 places directly through
//! `std::fs`, each choosing for itself whether to buffer, batch or stream. A
//! read routed here is one the crate can change in one place: batch it with its
//! siblings, stream it in bounded chunks, or put it on a completion queue. A
//! ratchet row in `batten.toml` keeps a direct `std::fs` read from growing back
//! anywhere else.
//!
//! # What each entry point does today, measured
//!
//! * [`read_many`] submits every read before awaiting any, through compio: on
//!   Linux one `io_uring` batch (falling back to compio's pool where the ring is
//!   refused), IOCP on Windows, a pool on macOS. Each file is ONE read of its
//!   known size; a growing buffer chains a read per doubling and measured
//!   slower than not batching at all.
//! * [`read_to_string`] and [`read`] are one file, read synchronously: a lone
//!   read has nothing to batch with, and a ring set up for one read costs more
//!   than the read. They are the seam a caller moves off when it can name its
//!   files together.
//!
//! # Effect
//!
//! Reads only. Reaches nothing in this crate, so it is a LEAF.

pub mod disk;
pub mod durable;
pub mod files;
#[cfg(feature = "test-util")]
pub mod memory;
pub mod reads;
pub mod standing;
pub mod stream;
