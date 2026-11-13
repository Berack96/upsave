//! Container, formats, digests, encryption and migration engine of upsave.

mod container;
mod error;
mod file;

pub use container::{
    CONTAINER_VERSION, Compression, HEADER_LEN, Header, Loaded, MAGIC, Meta, decode, encode,
    read_meta, replace_meta,
};
pub use error::{Error, Result};
pub use file::{Source, backup_path, load_or_recover, save_meta, write_atomic, write_with_backups};
