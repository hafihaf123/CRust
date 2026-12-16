//! Core compiler context: typed arena handles, Dual-View coordinates,
//! string interning, and immutable source ownership.
//!
//! # Architectural Role
//!
//! `ctx` is a strict leaf module with zero internal crate dependencies.
//! All downstream passes communicate via compact `u32`-backed ID handles
//! (e.g., [`FileId`], [`SymId`], [`NodeId`]) minted by [`IndexVec`] arenas.
//!
//! # Dual-View Coordinates
//!
//! - **View A (raw `.cr` source):** addressed by [`ByteSpan`] (UTF-8 byte
//!   offsets into immutable buffers owned by [`SourceMap`]).
//! - **View B (preprocessed stream):** tagged with [`SourceOrigin`]
//!   (1-based line numbers derived from `cc -E` linemarkers).

mod id;
mod index_vec;
mod interner;
mod source_map;
mod span;
pub mod sym;

pub use id::*;
pub use index_vec::IndexVec;
#[allow(unused_imports)]
pub use interner::StringInterner;
#[allow(unused_imports)]
pub use source_map::*;
#[allow(unused_imports)]
pub use span::*;
