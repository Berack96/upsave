//! Binary container v1: 58-byte header, metadata in clear, compressed payload.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use lz4_flex::frame::{FrameDecoder, FrameEncoder};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::xxh3_64;

use crate::{Error, Result};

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

/// Serialization of the state. Unless encrypted, a JSON, RON or TOML file is a text document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    /// `postcard`: compact, the default.
    #[default]
    Binary,
    Json,
    #[cfg(feature = "ron")]
    Ron,
    #[cfg(feature = "msgpack")]
    MessagePack,
    #[cfg(feature = "toml")]
    Toml,
}

/// Fields of the header chosen by the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    pub format: Format,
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
pub fn encode<T: Serialize>(value: &T, meta: &Meta, header: &Header) -> Result<Vec<u8>> {
    if header.format != Format::Binary {
        todo!()
    }
    let payload = postcard::to_stdvec(value).map_err(|e| Error::Encode(e.to_string()))?;
    encode_payload(&payload, meta, header)
}

/// Default of `Limits::max_payload`: 256 MiB.
pub const DEFAULT_MAX_PAYLOAD: usize = 256 * 1024 * 1024;

/// Bounds that protect decoding from crafted files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest uncompressed payload accepted, in bytes: the memory the loaded data may take.
    /// For dynamic values it also bounds, roughly, the memory of the decoded `Value`s.
    pub max_payload: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_payload: DEFAULT_MAX_PAYLOAD,
        }
    }
}

/// `decode` with the given limits instead of the default ones.
pub fn decode_with<T: DeserializeOwned>(bytes: &[u8], limits: &Limits) -> Result<Loaded<T>> {
    let (header, meta, payload) = decode_payload(bytes, limits)?;
    let value = postcard::from_bytes(&payload).map_err(|e| Error::Decode(e.to_string()))?;
    Ok(Loaded {
        header,
        meta,
        value,
    })
}

/// Verifies and decodes a whole container.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<Loaded<T>> {
    decode_with(bytes, &Limits::default())
}

/// Reads header and metadata only, without reading the payload.
pub fn read_meta(mut reader: impl Read) -> Result<(Header, Meta)> {
    let mut head = Vec::with_capacity(HEADER_LEN);
    (&mut reader)
        .take(HEADER_LEN as u64)
        .read_to_end(&mut head)?;
    let (header, meta_len) = parse_header(&head)?;
    // Grows with the bytes actually read: a forged `meta_len` cannot make it allocate.
    let mut meta = Vec::new();
    reader.take(meta_len as u64).read_to_end(&mut meta)?;
    if meta.len() != meta_len {
        return Err(Error::DigestMismatch);
    }
    Ok((header, decode_meta(&meta)?))
}

/// Returns the container with `meta` in place of its metadata and the same payload bytes.
pub fn replace_meta(bytes: &[u8], meta: &Meta) -> Result<Vec<u8>> {
    let (header, _, payload) = split(bytes)?;
    assemble(&header, meta, payload)
}

/// Compresses an already serialized payload and wraps it in a container.
pub(crate) fn encode_payload(payload: &[u8], meta: &Meta, header: &Header) -> Result<Vec<u8>> {
    assemble(header, meta, &compress(header.compression, payload)?)
}

/// Verifies a container and returns its header, metadata and decompressed payload.
pub(crate) fn decode_payload(bytes: &[u8], limits: &Limits) -> Result<(Header, Meta, Vec<u8>)> {
    let (header, meta, payload) = split(bytes)?;
    let payload = decompress(header.compression, payload, limits.max_payload)?;
    Ok((header, decode_meta(meta)?, payload))
}

const FLAG_COMPRESSION: u8 = 0b011;
const FLAG_ENCRYPTED: u8 = 0b100;
const FORMAT_BINARY: u8 = 0;

impl Compression {
    fn code(self) -> u8 {
        match self {
            Compression::None => 0,
            Compression::Fast => 1,
            #[cfg(feature = "zstd")]
            Compression::Small => 2,
        }
    }

    fn from_code(code: u8) -> Result<Self> {
        match code {
            0 => Ok(Compression::None),
            1 => Ok(Compression::Fast),
            #[cfg(feature = "zstd")]
            2 => Ok(Compression::Small),
            _ => Err(Error::UnsupportedContainer),
        }
    }
}

fn assemble(header: &Header, meta: &Meta, payload: &[u8]) -> Result<Vec<u8>> {
    let meta = postcard::to_stdvec(meta).map_err(|e| Error::Encode(e.to_string()))?;
    let meta_len = u32::try_from(meta.len())
        .map_err(|_| Error::Encode("metadata larger than 4 GiB".into()))?;

    let mut bytes = Vec::with_capacity(HEADER_LEN + meta.len() + payload.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.push(CONTAINER_VERSION);
    bytes.push(header.compression.code());
    bytes.push(FORMAT_BINARY);
    bytes.push(0); // key_id: not encrypted
    bytes.extend_from_slice(&header.schema_version.to_le_bytes());
    bytes.extend_from_slice(&meta_len.to_le_bytes());
    bytes.extend_from_slice(&header.schema_hash);
    bytes.extend_from_slice(&[0; 28]); // digest and header_crc, written below
    bytes.extend_from_slice(&meta);
    bytes.extend_from_slice(payload);

    let digest = xxh3_64(&bytes[HEADER_LEN..]);
    bytes[30..38].copy_from_slice(&digest.to_le_bytes());
    let crc = crc32fast::hash(&bytes[..54]);
    bytes[54..58].copy_from_slice(&crc.to_le_bytes());
    Ok(bytes)
}

/// Verifies the whole container and splits it into header, metadata and payload.
pub(crate) fn split(bytes: &[u8]) -> Result<(Header, &[u8], &[u8])> {
    let (header, meta_len) = parse_header(bytes)?;
    let body = &bytes[HEADER_LEN..];
    if body.len() < meta_len {
        return Err(Error::DigestMismatch);
    }
    let mut digest = [0; 24];
    digest[..8].copy_from_slice(&xxh3_64(body).to_le_bytes());
    if bytes[30..54] != digest {
        return Err(Error::DigestMismatch);
    }
    let (meta, payload) = body.split_at(meta_len);
    Ok((header, meta, payload))
}

/// Checks the header at the start of `bytes` and returns it with the metadata length.
fn parse_header(bytes: &[u8]) -> Result<(Header, usize)> {
    if bytes.len() < MAGIC.len() || bytes[..4] != MAGIC {
        return Err(Error::WrongMagic);
    }
    if bytes.len() < HEADER_LEN {
        return Err(Error::HeaderCorrupted);
    }
    let crc = u32::from_le_bytes(bytes[54..58].try_into().unwrap());
    if crc32fast::hash(&bytes[..54]) != crc {
        return Err(Error::HeaderCorrupted);
    }
    let flags = bytes[5];
    if bytes[4] != CONTAINER_VERSION
        || flags & !(FLAG_COMPRESSION | FLAG_ENCRYPTED) != 0
        || bytes[6] != FORMAT_BINARY
    {
        return Err(Error::UnsupportedContainer);
    }
    let compression = Compression::from_code(flags & FLAG_COMPRESSION)?;
    if flags & FLAG_ENCRYPTED != 0 {
        return Err(Error::DecryptFailed);
    }
    let header = Header {
        format: Format::Binary,
        compression,
        schema_version: u16::from_le_bytes(bytes[8..10].try_into().unwrap()),
        schema_hash: bytes[14..30].try_into().unwrap(),
    };
    let meta_len = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    Ok((header, meta_len))
}

fn decode_meta(bytes: &[u8]) -> Result<Meta> {
    postcard::from_bytes(bytes).map_err(|e| Error::Decode(e.to_string()))
}

fn compress(compression: Compression, payload: &[u8]) -> Result<Vec<u8>> {
    match compression {
        Compression::None => Ok(payload.to_vec()),
        Compression::Fast => {
            let mut encoder = FrameEncoder::new(Vec::new());
            encoder.write_all(payload)?;
            encoder.finish().map_err(|e| Error::Encode(e.to_string()))
        }
        #[cfg(feature = "zstd")]
        Compression::Small => Ok(zstd::encode_all(payload, 0)?),
    }
}

fn decompress(compression: Compression, payload: &[u8], limit: usize) -> Result<Vec<u8>> {
    match compression {
        Compression::None if payload.len() > limit => Err(Error::PayloadTooLarge { limit }),
        Compression::None => Ok(payload.to_vec()),
        Compression::Fast => read_limited(FrameDecoder::new(payload), limit),
        #[cfg(feature = "zstd")]
        Compression::Small => {
            let decoder = zstd::Decoder::with_buffer(payload);
            read_limited(decoder.map_err(|e| Error::Decode(e.to_string()))?, limit)
        }
    }
}

/// Reads at most one byte past `limit`, enough to tell that the data is too large.
fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    reader
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| Error::Decode(e.to_string()))?;
    if out.len() > limit {
        return Err(Error::PayloadTooLarge { limit });
    }
    Ok(out)
}
