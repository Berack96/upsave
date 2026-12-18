//! Save system for games with versioned migrations.
//!
//! Use the companion `upsave-derive` package for the `Saveable` and `Frozen`
//! derives and the `include_migrations!` macro. Enable the `cli` feature to build
//! the `upsave` command.

mod core;

pub use core::*;

#[cfg(feature = "glam")]
#[doc(hidden)]
pub use glam;
