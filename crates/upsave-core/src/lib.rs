//! Container, formats, digests, encryption and migration engine of upsave.

mod container;
mod error;

pub use container::{
    CONTAINER_VERSION, Compression, HEADER_LEN, Header, Loaded, MAGIC, Meta, decode, encode,
    read_meta, replace_meta,
};
pub use error::{Error, Result};
