//! Binary container v1: 58-byte header, metadata in clear, compressed payload.

use std::collections::BTreeMap;
use std::io::Read;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Result;

pub const MAGIC: [u8; 4] = *b"UPSV";
pub const CONTAINER_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 58;

/// Compression of the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compression {
    None,
    /// LZ4 frame: fast, the default.
    #[default]
    Fast,
    /// zstd frame: smaller and slower.
    #[cfg(feature = "zstd")]
    Small,
}

/// Fields of the header chosen by the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    pub compression: Compression,
    pub schema_version: u16,
    pub schema_hash: [u8; 16],
}

/// Metadata of a save, always in clear and never migrated: its structure is fixed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Meta {
    pub slot_name: String,
    /// Unix time in seconds, set by the game.
    pub saved_at: u64,
    pub play_time_secs: u64,
    pub fields: BTreeMap<String, String>,
    pub screenshot: Option<Vec<u8>>,
}

/// A decoded file.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded<T> {
    pub header: Header,
    pub meta: Meta,
    pub value: T,
}

/// Serializes, compresses and wraps `value` in a container.
pub fn encode<T: Serialize>(_value: &T, _meta: &Meta, _header: &Header) -> Result<Vec<u8>> {
    todo!()
}

/// Verifies and decodes a whole container.
pub fn decode<T: DeserializeOwned>(_bytes: &[u8]) -> Result<Loaded<T>> {
    todo!()
}

/// Reads header and metadata only, without reading the payload.
pub fn read_meta(_reader: impl Read) -> Result<(Header, Meta)> {
    todo!()
}

/// Returns the container with `meta` in place of its metadata and the same payload bytes.
pub fn replace_meta(_bytes: &[u8], _meta: &Meta) -> Result<Vec<u8>> {
    todo!()
}
