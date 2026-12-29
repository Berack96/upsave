//! Container v1: 58-byte header, metadata in clear, compressed payload; or, for the text
//! formats, a text document with the same fields.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::ops::Range;

use lz4_flex::frame::{FrameDecoder, FrameEncoder};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::{Xxh3, xxh3_64};

#[cfg(feature = "encrypt")]
use chacha20poly1305::aead::{Aead, Generate, Payload};
#[cfg(feature = "encrypt")]
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};

use super::canonical::canonical_json;
use super::{base64, exact};
use crate::{Error, Result};

pub const MAGIC: [u8; 4] = *b"UPSV";
pub const CONTAINER_VERSION: u8 = 1;
/// `container_version` of the JSON documents written; version 1 is read too.
const JSON_VERSION: u8 = 2;
/// Nesting that `serde_json` reads, the document included.
const JSON_DEPTH: usize = 127;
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

/// Serializes, compresses and wraps `value` in a container, or in a text document. Data over the
/// default limits gives `PayloadTooLarge`: it would not load.
pub fn encode<T: Serialize>(value: &T, meta: &Meta, header: &Header) -> Result<Vec<u8>> {
    encode_with(value, meta, header, &Limits::default())
}

/// `encode` with the limits `decode_with` will read the file with.
pub fn encode_with<T: Serialize>(
    value: &T,
    meta: &Meta,
    header: &Header,
    limits: &Limits,
) -> Result<Vec<u8>> {
    if header.format.is_text() {
        return encode_text(value, meta, header, limits, JSON_DEPTH);
    }
    encode_payload(&serialize(header.format, value)?, meta, header, limits)
}

/// Default of `Limits::max_payload`: 256 MiB.
pub const DEFAULT_MAX_PAYLOAD: usize = 256 * 1024 * 1024;

/// Bounds that protect decoding from crafted files; encoding respects them too, so that what is
/// saved loads with the same limits.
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
    if !bytes.starts_with(&MAGIC) {
        return decode_text(bytes, limits);
    }
    let (header, meta, payload) = decode_payload(bytes, limits)?;
    let value = deserialize(header.format, &payload)?;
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

/// Reads header and metadata only, without reading the payload. A text file is read whole.
pub fn read_meta(reader: impl Read) -> Result<(Header, Meta)> {
    read_meta_with(reader, &Limits::default())
}

/// `read_meta` with the given limits, which bound a text file.
pub fn read_meta_with(mut reader: impl Read, limits: &Limits) -> Result<(Header, Meta)> {
    let mut head = Vec::with_capacity(HEADER_LEN);
    (&mut reader)
        .take(HEADER_LEN as u64)
        .read_to_end(&mut head)?;
    if !head.starts_with(&MAGIC) {
        // Data that does not compress is a little larger once compressed, never twice as large.
        let limit = limits.max_payload;
        let most = limit.saturating_mul(2);
        reader
            .take((most as u64).saturating_add(1))
            .read_to_end(&mut head)?;
        if head.len() > most {
            return Err(Error::PayloadTooLarge { limit });
        }
        let loaded = decode_text::<IgnoredAny>(&head, limits)?;
        return Ok((loaded.header, loaded.meta));
    }
    let (header, meta_len) = parse_header(&head)?;
    // Grows with the bytes actually read: a forged `meta_len` cannot make it allocate.
    let mut meta = Vec::new();
    reader.take(meta_len as u64).read_to_end(&mut meta)?;
    if meta.len() != meta_len {
        return Err(Error::DigestMismatch);
    }
    Ok((header, decode_meta(&meta)?))
}

/// Returns the container with `meta` in place of its metadata and the same payload bytes; a text
/// file keeps the same data.
pub fn replace_meta(bytes: &[u8], meta: &Meta) -> Result<Vec<u8>> {
    replace_meta_with(bytes, meta, &Limits::default())
}

/// `replace_meta` with the limits the file is loaded with: in a text file they bound the metadata
/// too.
pub fn replace_meta_with(bytes: &[u8], meta: &Meta, limits: &Limits) -> Result<Vec<u8>> {
    if !bytes.starts_with(&MAGIC) {
        return replace_meta_text(bytes, meta, limits);
    }
    let (header, _, payload) = split(bytes)?;
    decompress(header.compression, payload, limits.max_payload)?;
    assemble(&header, meta, payload)
}

/// `replace_meta` on a text file: the data is read without its type and written back as it is.
fn replace_meta_text(bytes: &[u8], meta: &Meta, limits: &Limits) -> Result<Vec<u8>> {
    let header = decode_text::<IgnoredAny>(bytes, limits)?.header;
    match header.format {
        #[cfg(feature = "ron")]
        Format::Ron => {
            let data = decode_text::<Box<ron::value::RawValue>>(bytes, limits)?.value;
            encode_text(&data, meta, &header, limits, usize::MAX)
        }
        #[cfg(feature = "toml")]
        Format::Toml => {
            let data = decode_text::<toml::Value>(bytes, limits)?.value;
            encode_text(&data, meta, &header, limits, usize::MAX)
        }
        _ => {
            let data = decode_text::<Box<serde_json::value::RawValue>>(bytes, limits)?.value;
            encode_text(&data, meta, &header, limits, usize::MAX)
        }
    }
}

/// Keys that encrypt payloads: the current one encrypts the files written, and each key decrypts
/// the files whose `key_id` is its id.
#[cfg(feature = "encrypt")]
#[derive(Clone)]
pub struct KeyRing {
    current: u8,
    keys: BTreeMap<u8, [u8; 32]>,
}

#[cfg(feature = "encrypt")]
impl KeyRing {
    /// A ring whose key `id` encrypts the files written.
    pub fn new(id: u8, key: [u8; 32]) -> KeyRing {
        KeyRing {
            current: id,
            keys: [(id, key)].into(),
        }
    }

    /// Adds a key that only decrypts, so the files it encrypted can still be read. An id already
    /// in the ring keeps its key.
    pub fn old(mut self, id: u8, key: [u8; 32]) -> KeyRing {
        self.keys.entry(id).or_insert(key);
        self
    }

    fn cipher(&self, id: u8) -> Result<XChaCha20Poly1305> {
        let key = self.keys.get(&id).ok_or(Error::DecryptFailed)?;
        Ok(XChaCha20Poly1305::new(&Key::from(*key)))
    }
}

/// `encode` with the payload encrypted by the current key of `keys`, always in the binary
/// container, whatever the format.
#[cfg(feature = "encrypt")]
pub fn encode_encrypted<T: Serialize>(
    value: &T,
    meta: &Meta,
    header: &Header,
    keys: &KeyRing,
) -> Result<Vec<u8>> {
    encode_encrypted_with(value, meta, header, keys, &Limits::default())
}

/// `encode_encrypted` with the limits `decode_encrypted` will read the file with.
#[cfg(feature = "encrypt")]
pub fn encode_encrypted_with<T: Serialize>(
    value: &T,
    meta: &Meta,
    header: &Header,
    keys: &KeyRing,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let payload = serialize(header.format, value)?;
    if header.format == Format::Json {
        check_nesting(&payload, JSON_DEPTH)?;
    }
    encode_payload_encrypted(&payload, meta, header, keys, limits)
}

/// `decode_with` that also reads the files encrypted with one of `keys`.
#[cfg(feature = "encrypt")]
pub fn decode_encrypted<T: DeserializeOwned>(
    bytes: &[u8],
    keys: &KeyRing,
    limits: &Limits,
) -> Result<Loaded<T>> {
    if !bytes.starts_with(&MAGIC) {
        return decode_text(bytes, limits);
    }
    let (header, meta, payload) = decode_payload_encrypted(bytes, keys, limits)?;
    let value = deserialize(header.format, &payload)?;
    Ok(Loaded {
        header,
        meta,
        value,
    })
}

/// `replace_meta` on a container encrypted with one of `keys`: the payload is encrypted again,
/// by the current key. A container not encrypted gives `DecryptFailed`.
#[cfg(feature = "encrypt")]
pub fn replace_meta_encrypted(
    bytes: &[u8],
    meta: &Meta,
    keys: &KeyRing,
    limits: &Limits,
) -> Result<Vec<u8>> {
    parse_header(bytes)?;
    if bytes[5] & FLAG_ENCRYPTED == 0 {
        return Err(Error::DecryptFailed);
    }
    let (header, _, payload) = open(bytes, keys)?;
    decompress(header.compression, &payload, limits.max_payload)?;
    seal(&header, meta, &payload, keys)
}

/// Id of the key that encrypted the container `bytes`; `None` if it is not encrypted or its
/// header is not valid.
#[cfg(feature = "encrypt")]
pub fn key_id(bytes: &[u8]) -> Option<u8> {
    parse_header(bytes).ok()?;
    (bytes[5] & FLAG_ENCRYPTED != 0).then_some(bytes[7])
}

/// `split` that decrypts the payload of an encrypted container with `keys`.
#[cfg(feature = "encrypt")]
fn open<'a>(bytes: &'a [u8], keys: &KeyRing) -> Result<(Header, &'a [u8], Vec<u8>)> {
    let (header, meta_len) = parse_header(bytes)?;
    if bytes[5] & FLAG_ENCRYPTED == 0 {
        let (header, meta, payload) = split(bytes)?;
        return Ok((header, meta, payload.to_vec()));
    }
    let body = &bytes[HEADER_LEN..];
    let (meta, payload) = body
        .split_at_checked(meta_len)
        .ok_or(Error::DecryptFailed)?;
    let aad = [&bytes[..30], meta].concat();
    let payload = keys
        .cipher(bytes[7])?
        .decrypt(
            &XNonce::try_from(&bytes[30..54]).unwrap(),
            Payload {
                msg: payload,
                aad: &aad,
            },
        )
        .map_err(|_| Error::DecryptFailed)?;
    Ok((header, meta, payload))
}

/// Wraps a compressed payload in a container, encrypted by the current key of `keys` with the
/// header and the metadata as associated data.
#[cfg(feature = "encrypt")]
fn seal(header: &Header, meta: &Meta, payload: &[u8], keys: &KeyRing) -> Result<Vec<u8>> {
    let mut bytes = head(
        header,
        meta,
        FLAG_ENCRYPTED,
        keys.current,
        payload.len() + 16,
    )?;
    let aad = [&bytes[..30], &bytes[HEADER_LEN..]].concat();
    let nonce = XNonce::try_generate().map_err(|e| Error::Encode(e.to_string()))?;
    let payload = keys
        .cipher(keys.current)?
        .encrypt(
            &nonce,
            Payload {
                msg: payload,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Encode("cannot encrypt the payload".into()))?;
    bytes[30..54].copy_from_slice(&nonce);
    bytes.extend_from_slice(&payload);
    Ok(with_crc(bytes))
}

/// Checks the integrity of a file without decoding its state; of an encrypted file, only the
/// header. Returns whether the content was checked too.
pub fn verify(bytes: &[u8]) -> Result<bool> {
    verify_with(bytes, &Limits::default())
}

/// `verify` with the limits the file is loaded with.
pub fn verify_with(bytes: &[u8], limits: &Limits) -> Result<bool> {
    if bytes.starts_with(&MAGIC) {
        match split(bytes) {
            // Without the key only the header can be checked.
            Err(Error::DecryptFailed) => Ok(false),
            result => {
                let (header, _, payload) = result?;
                verify_decompressed(header.compression, payload, limits.max_payload).map(|()| true)
            }
        }
    } else {
        verify_text(bytes, limits).map(|()| true)
    }
}

/// Whether `bytes` are a container with an encrypted payload.
pub(crate) fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC)
        && bytes
            .get(5)
            .is_some_and(|flags| flags & FLAG_ENCRYPTED != 0)
}

/// `verify_with` that decrypts the encrypted files with `keys`; `false` if none of them does.
#[cfg(feature = "encrypt")]
pub(crate) fn verify_encrypted(bytes: &[u8], keys: &KeyRing, limits: &Limits) -> Result<bool> {
    if !is_encrypted(bytes) {
        return verify_with(bytes, limits);
    }
    match open(bytes, keys) {
        Err(Error::DecryptFailed) => Ok(false),
        result => {
            let (header, _, payload) = result?;
            verify_decompressed(header.compression, &payload, limits.max_payload).map(|()| true)
        }
    }
}

/// Compresses an already serialized payload and wraps it in a container.
pub(crate) fn encode_payload(
    payload: &[u8],
    meta: &Meta,
    header: &Header,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let compressed = compress_cow(header.compression, payload, limits.max_payload)?;
    assemble(header, meta, &compressed)
}

/// Verifies a file and returns its header, metadata and decompressed payload: of a JSON
/// document, its data.
pub(crate) fn decode_payload(bytes: &[u8], limits: &Limits) -> Result<(Header, Meta, Vec<u8>)> {
    if !bytes.starts_with(&MAGIC) {
        return decode_json_payload(bytes, limits);
    }
    let (header, meta, payload) = split(bytes)?;
    unpack(header, meta, payload, limits)
}

/// `encode_payload` with the payload encrypted by the current key of `keys`.
#[cfg(feature = "encrypt")]
pub(crate) fn encode_payload_encrypted(
    payload: &[u8],
    meta: &Meta,
    header: &Header,
    keys: &KeyRing,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let compressed = compress_cow(header.compression, payload, limits.max_payload)?;
    seal(header, meta, &compressed, keys)
}

/// `decode_payload` that also reads the containers encrypted with one of `keys`.
#[cfg(feature = "encrypt")]
pub(crate) fn decode_payload_encrypted(
    bytes: &[u8],
    keys: &KeyRing,
    limits: &Limits,
) -> Result<(Header, Meta, Vec<u8>)> {
    if !bytes.starts_with(&MAGIC) {
        return decode_json_payload(bytes, limits);
    }
    let (header, meta, payload) = open(bytes, keys)?;
    unpack(header, meta, &payload, limits)
}

fn decode_json_payload(bytes: &[u8], limits: &Limits) -> Result<(Header, Meta, Vec<u8>)> {
    let (header, text) = open_text(bytes, limits)?;
    if header.format != Format::Json {
        return Err(Error::UnsupportedContainer);
    }
    let (meta, data) = document::<Box<serde_json::value::RawValue>>(header.format, &text)?;
    Ok((header, meta, data.get().as_bytes().to_vec()))
}

/// Whether `bytes` are a save `decode_payload` can read, maybe damaged: a container or a JSON
/// document. A compressed file that does not decompress within `limits` counts as one.
pub(crate) fn is_save(bytes: &[u8], limits: &Limits) -> bool {
    if bytes.starts_with(&MAGIC) {
        return true;
    }
    let is_json = |text: &[u8]| {
        text.trim_ascii_start().starts_with(b"{")
            && match serde_json::from_slice::<BTreeMap<String, IgnoredAny>>(text) {
                Ok(root) => root.contains_key("upsave"),
                // Damaged: where the name is cannot be told.
                Err(_) => text.windows(8).any(|w| w == b"\"upsave\""),
            }
    };
    match text_compression(bytes) {
        Ok(Compression::None) => is_json(bytes),
        Ok(compression) => {
            decompress(compression, bytes, limits.max_payload).map_or(true, |text| is_json(&text))
        }
        Err(_) => true,
    }
}

fn unpack(
    header: Header,
    meta: &[u8],
    payload: &[u8],
    limits: &Limits,
) -> Result<(Header, Meta, Vec<u8>)> {
    let payload = decompress(header.compression, payload, limits.max_payload)?;
    Ok((header, decode_meta(meta)?, payload))
}

const FLAG_COMPRESSION: u8 = 0b011;
const FLAG_ENCRYPTED: u8 = 0b100;
const LZ4_MAGIC: [u8; 4] = [0x04, 0x22, 0x4D, 0x18];
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

impl Format {
    fn code(self) -> u8 {
        match self {
            Format::Binary => 0,
            Format::Json => 1,
            #[cfg(feature = "ron")]
            Format::Ron => 2,
            #[cfg(feature = "msgpack")]
            Format::MessagePack => 3,
            #[cfg(feature = "toml")]
            Format::Toml => 4,
        }
    }

    fn from_code(code: u8) -> Result<Self> {
        match code {
            0 => Ok(Format::Binary),
            1 => Ok(Format::Json),
            #[cfg(feature = "ron")]
            2 => Ok(Format::Ron),
            #[cfg(feature = "msgpack")]
            3 => Ok(Format::MessagePack),
            #[cfg(feature = "toml")]
            4 => Ok(Format::Toml),
            _ => Err(Error::UnsupportedContainer),
        }
    }

    fn is_text(self) -> bool {
        match self {
            Format::Binary => false,
            Format::Json => true,
            #[cfg(feature = "ron")]
            Format::Ron => true,
            #[cfg(feature = "msgpack")]
            Format::MessagePack => false,
            #[cfg(feature = "toml")]
            Format::Toml => true,
        }
    }
}

pub(crate) fn serialize<T: Serialize>(format: Format, value: &T) -> Result<Vec<u8>> {
    let bytes = match format {
        Format::Binary => postcard::to_stdvec(value).map_err(|e| e.to_string()),
        Format::Json => serde_json::to_vec_pretty(value).map_err(|e| e.to_string()),
        #[cfg(feature = "ron")]
        Format::Ron => ron::ser::to_string_pretty(value, Default::default())
            .map(String::into_bytes)
            .map_err(|e| e.to_string()),
        #[cfg(feature = "msgpack")]
        Format::MessagePack => rmp_serde::to_vec_named(value).map_err(|e| e.to_string()),
        #[cfg(feature = "toml")]
        Format::Toml => toml::to_string(value)
            .map(String::into_bytes)
            .map_err(|e| e.to_string()),
    };
    bytes.map_err(Error::Encode)
}

fn deserialize<T: DeserializeOwned>(format: Format, bytes: &[u8]) -> Result<T> {
    let value = match format {
        Format::Binary => postcard::from_bytes(bytes).map_err(|e| e.to_string()),
        Format::Json => exact::from_slice(bytes).map_err(|e| e.to_string()),
        #[cfg(feature = "ron")]
        Format::Ron => ron::de::from_bytes(bytes).map_err(|e| e.to_string()),
        #[cfg(feature = "msgpack")]
        Format::MessagePack => rmp_serde::from_slice(bytes).map_err(|e| e.to_string()),
        #[cfg(feature = "toml")]
        Format::Toml => toml::from_slice(bytes).map_err(|e| e.to_string()),
    };
    value.map_err(Error::Decode)
}

/// The `upsave` object at the top of a text document: the fields of the binary header.
#[derive(Serialize, Deserialize)]
struct TextHeader {
    container_version: u8,
    format: u8,
    schema_version: u16,
    schema_hash: String,
    /// xxh3-64 of the canonical text of the document without this field.
    digest: String,
}

#[derive(Serialize, Deserialize)]
struct Document<M, T> {
    upsave: TextHeader,
    meta: M,
    data: T,
}

/// `Meta` in a JSON document, with the screenshot in base64.
#[derive(Serialize, Deserialize)]
struct JsonMeta(#[serde(with = "JsonMetaFields")] Meta);

/// Borrowed `Meta` for serializing a JSON document without cloning the screenshot.
#[derive(Serialize)]
struct JsonMetaRef<'a>(#[serde(with = "JsonMetaFields")] &'a Meta);

#[derive(Serialize, Deserialize)]
#[serde(remote = "Meta")]
struct JsonMetaFields {
    slot_name: String,
    saved_at: u64,
    play_time_secs: u64,
    fields: BTreeMap<String, String>,
    #[serde(default, with = "base64")]
    screenshot: Option<Vec<u8>>,
}

/// The metadata and the data of a text document.
fn document<T: DeserializeOwned>(format: Format, text: &[u8]) -> Result<(Meta, T)> {
    if format == Format::Json {
        let doc: Document<JsonMeta, T> = deserialize(format, text)?;
        return Ok((doc.meta.0, doc.data));
    }
    let doc: Document<Meta, T> = deserialize(format, text)?;
    Ok((doc.meta, doc.data))
}

/// Rejects the JSON nested more than `max` levels, which `serde_json` would not read.
#[cfg(feature = "encrypt")]
fn check_nesting(json: &[u8], max: usize) -> Result<()> {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    for byte in json {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => depth += 1,
            b']' | b'}' if !quoted => depth -= 1,
            _ => {}
        }
        if depth > max {
            let message = format!("JSON holds at most {max} levels of nesting");
            return Err(Error::Encode(message));
        }
    }
    Ok(())
}

/// Placeholder for the 16-hex-digit digest, overwritten in place once hashed.
const DIGEST_PLACEHOLDER: &str = "0000000000000000";

/// `max_depth` bounds the nesting of a JSON document: the readers of dynamic values have no limit.
pub(crate) fn encode_text<T: Serialize>(
    value: &T,
    meta: &Meta,
    header: &Header,
    limits: &Limits,
    max_depth: usize,
) -> Result<Vec<u8>> {
    let format = header.format;
    let json = format == Format::Json;
    let schema_hash: String = header
        .schema_hash
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let write = |digest: String| {
        let upsave = TextHeader {
            container_version: if json {
                JSON_VERSION
            } else {
                CONTAINER_VERSION
            },
            format: format.code(),
            schema_version: header.schema_version,
            schema_hash: schema_hash.clone(),
            digest,
        };
        let data = value;
        match json {
            true => {
                let meta = JsonMetaRef(meta);
                serialize(format, &Document { upsave, meta, data })
            }
            false => serialize(format, &Document { upsave, meta, data }),
        }
    };
    #[cfg(feature = "toml")]
    if format == Format::Toml {
        let text = write(String::new())?;
        // Any other value comes before the tables, and the file would not be recognized; `None` is
        // left out, and the file would not pass the checks.
        if !text.starts_with(b"[") || document::<IgnoredAny>(format, &text).is_err() {
            return Err(Error::Encode(
                "the root of a TOML save must be a table".into(),
            ));
        }
        let (_, hash) = canonical(format, &text).map_err(|e| Error::Encode(e.to_string()))?;
        let text = write(format!("{hash:016x}"))?;
        return compress_owned(header.compression, text, limits.max_payload);
    }
    let mut text = write(DIGEST_PLACEHOLDER.into())?;
    let at = text
        .windows(18)
        .position(|w| w == b"\"0000000000000000\"")
        .expect("serialized TextHeader contains the digest placeholder");
    let hash = if json {
        let text_str = std::str::from_utf8(&text).map_err(|e| Error::Encode(e.to_string()))?;
        match max_depth {
            usize::MAX => {
                hash_without_spacing::<false>(text_str, Some(at + 1..at + 17), usize::MAX)?
            }
            max => hash_without_spacing::<true>(text_str, Some(at + 1..at + 17), max)?,
        }
    } else {
        // RON must round-trip through `canonical` just as `open_text` checks it on read.
        let (_, hash) = canonical(format, &text).map_err(|e| Error::Encode(e.to_string()))?;
        hash
    };
    write_hex_u64(&mut text[at + 1..at + 17], hash);
    compress_owned(header.compression, text, limits.max_payload)
}

/// Decompresses a text file if needed, verifies its digest and decodes it.
fn decode_text<T: DeserializeOwned>(bytes: &[u8], limits: &Limits) -> Result<Loaded<T>> {
    let (header, text) = open_text(bytes, limits)?;
    let (meta, value) = document(header.format, &text)?;
    Ok(Loaded {
        header,
        meta,
        value,
    })
}

/// The compression of a text file, from its first bytes.
fn text_compression(bytes: &[u8]) -> Result<Compression> {
    if bytes.starts_with(&LZ4_MAGIC) {
        Ok(Compression::Fast)
    } else if bytes.starts_with(&ZSTD_MAGIC) {
        Compression::from_code(2) // zstd, unsupported without the `zstd` feature
    } else {
        Ok(Compression::None)
    }
}

/// Decompresses a text file if needed and verifies its digest.
fn open_text<'a>(bytes: &'a [u8], limits: &Limits) -> Result<(Header, Cow<'a, [u8]>)> {
    let compression = text_compression(bytes)?;
    let text = decompress_cow(compression, bytes, limits.max_payload).map_err(|e| match e {
        Error::Decode(_) => Error::DigestMismatch,
        e => e,
    })?;
    let format = text_format(&text)?;
    let (upsave, hash) = canonical(format, &text)?;
    let header = check_text_header(format, compression, &upsave, hash)?;
    Ok((header, text))
}

fn text_format(text: &[u8]) -> Result<Format> {
    match text.iter().find(|b| !b.is_ascii_whitespace()) {
        Some(b'{') => Ok(Format::Json),
        #[cfg(feature = "ron")]
        Some(b'(') => Ok(Format::Ron),
        #[cfg(feature = "toml")]
        Some(b'[') => Ok(Format::Toml),
        _ => Err(Error::WrongMagic),
    }
}

fn check_text_header(
    format: Format,
    compression: Compression,
    upsave: &TextHeader,
    hash: u64,
) -> Result<Header> {
    // First: a damaged version or format is a corrupted file, not one of another version.
    if upsave.digest != format!("{hash:016x}") {
        return Err(Error::DigestMismatch);
    }
    let latest = match format {
        Format::Json => JSON_VERSION,
        _ => CONTAINER_VERSION,
    };
    if !(1..=latest).contains(&upsave.container_version) || upsave.format != format.code() {
        return Err(Error::UnsupportedContainer);
    }
    let schema_hash = parse_hash(&upsave.schema_hash).ok_or(Error::HeaderCorrupted)?;
    Ok(Header {
        format,
        compression,
        schema_version: upsave.schema_version,
        schema_hash,
    })
}

/// Verifies a text document like `decode_text::<IgnoredAny>`, parsing JSON once instead of twice.
fn verify_text(bytes: &[u8], limits: &Limits) -> Result<()> {
    let compression = text_compression(bytes)?;
    let text = decompress_cow(compression, bytes, limits.max_payload).map_err(|e| match e {
        Error::Decode(_) => Error::DigestMismatch,
        e => e,
    })?;
    let format = text_format(&text)?;
    if format != Format::Json {
        let (upsave, hash) = canonical(format, &text)?;
        let header = check_text_header(format, compression, &upsave, hash)?;
        document::<IgnoredAny>(header.format, &text)?;
        return Ok(());
    }
    let root = parse_json_root(&text)?;
    let hash = match root.upsave.container_version {
        1 => xxh3_64(&canonical_json(&text).map_err(|_| Error::DigestMismatch)?),
        _ => without_digest_hash(&text, &root.upsave.digest)?,
    };
    check_text_header(Format::Json, compression, &root.upsave, hash)?;
    if root.duplicate_key || !root.has_data {
        return Err(Error::Decode("invalid document".into()));
    }
    let Some(meta) = root.meta else {
        return Err(Error::Decode("missing field `meta`".into()));
    };
    serde_json::from_slice::<JsonMeta>(meta.get().as_bytes())
        .map_err(|e| Error::Decode(e.to_string()))?;
    Ok(())
}

struct JsonRoot<'a> {
    upsave: TextHeader,
    meta: Option<&'a serde_json::value::RawValue>,
    has_data: bool,
    duplicate_key: bool,
}

fn parse_json_root(text: &[u8]) -> Result<JsonRoot<'_>> {
    struct RootVisitor;

    impl<'de> serde::de::Visitor<'de> for RootVisitor {
        type Value = JsonRoot<'de>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a JSON document")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            use serde::de::Error as _;
            let (mut upsave, mut meta, mut has_data, mut duplicate_key) =
                (None, None, false, false);
            while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                match key.as_ref() {
                    "upsave" => {
                        if upsave.is_some() {
                            return Err(A::Error::duplicate_field("upsave"));
                        }
                        upsave = Some(map.next_value::<TextHeader>()?);
                    }
                    "meta" => {
                        if meta.is_some() {
                            duplicate_key = true;
                            map.next_value::<IgnoredAny>()?;
                        } else {
                            meta = Some(map.next_value::<&'de serde_json::value::RawValue>()?);
                        }
                    }
                    "data" => {
                        if has_data {
                            duplicate_key = true;
                        }
                        has_data = true;
                        map.next_value::<IgnoredAny>()?;
                    }
                    _ => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let upsave = upsave.ok_or_else(|| A::Error::missing_field("upsave"))?;
            Ok(JsonRoot {
                upsave,
                meta,
                has_data,
                duplicate_key,
            })
        }
    }

    struct Root<'a>(JsonRoot<'a>);

    impl<'de> Deserialize<'de> for Root<'de> {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            d.deserialize_map(RootVisitor).map(Root)
        }
    }

    serde_json::from_slice::<Root>(text)
        .map(|r| r.0)
        .map_err(|e| match e.is_data() {
            true => Error::WrongMagic,
            false => Error::DigestMismatch,
        })
}

/// The `upsave` object of a text document and the xxh3-64 of its canonical text without the
/// digest: for JSON and RON the text without spacing, for TOML and version 1 of JSON compact JSON
/// with sorted keys.
fn canonical(format: Format, text: &[u8]) -> Result<(TextHeader, u64)> {
    if format == Format::Json {
        #[derive(Deserialize)]
        struct Head {
            upsave: TextHeader,
        }
        let Head { upsave } = serde_json::from_slice(text).map_err(|e| match e.is_data() {
            true => Error::WrongMagic,
            false => Error::DigestMismatch,
        })?;
        // The versions after the last one too: they are told from a damaged file by their digest.
        let hash = match upsave.container_version {
            1 => xxh3_64(&canonical_json(text).map_err(|_| Error::DigestMismatch)?),
            _ => without_digest_hash(text, &upsave.digest)?,
        };
        return Ok((upsave, hash));
    }
    let doc: Result<serde_json::Value> = match format {
        #[cfg(feature = "ron")]
        Format::Ron => deserialize::<ron::Value>(format, text)
            .and_then(|v| serde_json::to_value(v).map_err(|e| Error::Decode(e.to_string()))),
        _ => deserialize(format, text),
    };
    let Ok(serde_json::Value::Object(mut doc)) = doc else {
        return Err(Error::DigestMismatch);
    };
    let upsave = doc.get_mut("upsave").ok_or(Error::WrongMagic)?;
    let header: TextHeader =
        serde_json::from_value(upsave.clone()).map_err(|_| Error::WrongMagic)?;
    // RON read without its types drops struct and variant names, which its own text keeps.
    #[cfg(feature = "ron")]
    if format == Format::Ron {
        let hash = without_digest_hash(text, &header.digest)?;
        return Ok((header, hash));
    }
    upsave.as_object_mut().map(|u| u.remove("digest"));
    let canonical = serde_json::to_vec(&doc).map_err(|e| Error::Encode(e.to_string()))?;
    Ok((header, xxh3_64(&canonical)))
}

/// xxh3-64 of the JSON or RON document `text` without spacing and with an empty string for `digest`.
fn without_digest_hash(text: &[u8], digest: &str) -> Result<u64> {
    let text = std::str::from_utf8(text).map_err(|_| Error::DigestMismatch)?;
    if digest.len() != 16
        || !digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(Error::DigestMismatch);
    }
    let mut needle = [b'"'; 18];
    needle[1..17].copy_from_slice(digest.as_bytes());
    let needle = std::str::from_utf8(&needle).unwrap();
    let skip = text.find(needle).map(|at| at + 1..at + 17);
    hash_without_spacing::<false>(text, skip, usize::MAX)
}

/// xxh3-64 of `text` without whitespace outside strings and chars, omitting `skip`.
/// When `CHECK_DEPTH` is true, also rejects JSON nested deeper than `max_depth`.
fn hash_without_spacing<const CHECK_DEPTH: bool>(
    text: &str,
    skip: Option<Range<usize>>,
    max_depth: usize,
) -> Result<u64> {
    let bytes = text.as_bytes();
    let mut hasher = Xxh3::new();
    // Batch small non-whitespace chunks so Xxh3 stays on its SIMD stripe path.
    let mut buf = [0u8; 4096];
    let mut buf_len = 0usize;
    let mut feed = |slice: &[u8]| {
        if slice.is_empty() {
            return;
        }
        if buf_len + slice.len() <= buf.len() {
            buf[buf_len..buf_len + slice.len()].copy_from_slice(slice);
            buf_len += slice.len();
            return;
        }
        if buf_len > 0 {
            hasher.update(&buf[..buf_len]);
            buf_len = 0;
        }
        if slice.len() >= buf.len() {
            hasher.update(slice);
        } else {
            buf[..slice.len()].copy_from_slice(slice);
            buf_len = slice.len();
        }
    };

    let mut depth = 0usize;
    let mut run = 0usize;
    let mut i = 0usize;
    let (mut skip_start, skip_end) = skip.map_or((bytes.len(), bytes.len()), |r| (r.start, r.end));

    let is_ascii_ws = |b: u8| b.is_ascii_whitespace() || b == 0x0B;
    while i < bytes.len() {
        let limit = skip_start;
        while i < limit {
            let b = bytes[i];
            if b < 0x80 {
                if is_ascii_ws(b) {
                    feed(&bytes[run..i]);
                    i += 1;
                    while i < limit && is_ascii_ws(bytes[i]) {
                        i += 1;
                    }
                    run = i;
                } else if b == b'"' || b == b'\'' {
                    let quote = b;
                    i += 1;
                    loop {
                        while i < limit && bytes[i] != quote && bytes[i] != b'\\' {
                            i += 1;
                        }
                        if i >= limit {
                            break;
                        }
                        if bytes[i] == b'\\' {
                            i = (i + 2).min(bytes.len());
                            if i > limit {
                                break;
                            }
                        } else {
                            i += 1;
                            break;
                        }
                    }
                    // If the string was interrupted at `skip_start`, skip the digest and finish it.
                    if i == skip_start && skip_start < skip_end {
                        feed(&bytes[run..i]);
                        i = skip_end;
                        run = i;
                        skip_start = bytes.len();
                        let end = bytes.len();
                        loop {
                            while i < end && bytes[i] != quote && bytes[i] != b'\\' {
                                i += 1;
                            }
                            if i >= end {
                                break;
                            }
                            if bytes[i] == b'\\' {
                                i = (i + 2).min(end);
                            } else {
                                i += 1;
                                break;
                            }
                        }
                        break;
                    }
                } else {
                    if CHECK_DEPTH {
                        match b {
                            b'[' | b'{' => {
                                depth += 1;
                                if depth > max_depth {
                                    let message =
                                        format!("JSON holds at most {max_depth} levels of nesting");
                                    return Err(Error::Encode(message));
                                }
                            }
                            b']' | b'}' => depth = depth.saturating_sub(1),
                            _ => {}
                        }
                    }
                    i += 1;
                }
            } else {
                let ch = text[i..].chars().next().unwrap();
                let len = ch.len_utf8();
                if ch.is_whitespace() {
                    feed(&bytes[run..i]);
                    i += len;
                    run = i;
                } else {
                    i += len;
                }
            }
        }
        if i == skip_start && skip_start < skip_end {
            feed(&bytes[run..i]);
            i = skip_end;
            run = i;
            skip_start = bytes.len();
        }
    }
    feed(&bytes[run..]);
    if buf_len > 0 {
        hasher.update(&buf[..buf_len]);
    }
    Ok(hasher.digest())
}

fn write_hex_u64(out: &mut [u8], value: u64) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = HEX[((value >> (60 - 4 * i)) & 0xF) as usize];
    }
}

fn parse_hash(hex: &str) -> Option<[u8; 16]> {
    let mut hash = [0; 16];
    if hex.len() != 32 {
        return None;
    }
    for (i, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(hash)
}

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
    let mut bytes = head(header, meta, 0, 0, payload.len())?;
    bytes.extend_from_slice(payload);
    let digest = xxh3_64(&bytes[HEADER_LEN..]);
    bytes[30..38].copy_from_slice(&digest.to_le_bytes());
    Ok(with_crc(bytes))
}

/// Header and metadata of a container, without digest or nonce and `header_crc`, preallocated for
/// `extra` trailing payload bytes.
fn head(header: &Header, meta: &Meta, flags: u8, key_id: u8, extra: usize) -> Result<Vec<u8>> {
    let meta = postcard::to_stdvec(meta).map_err(|e| Error::Encode(e.to_string()))?;
    let meta_len = u32::try_from(meta.len())
        .map_err(|_| Error::Encode("metadata larger than 4 GiB".into()))?;

    let mut bytes = Vec::with_capacity(HEADER_LEN + meta.len() + extra);
    bytes.extend_from_slice(&MAGIC);
    bytes.push(CONTAINER_VERSION);
    bytes.push(header.compression.code() | flags);
    bytes.push(header.format.code());
    bytes.push(key_id);
    bytes.extend_from_slice(&header.schema_version.to_le_bytes());
    bytes.extend_from_slice(&meta_len.to_le_bytes());
    bytes.extend_from_slice(&header.schema_hash);
    bytes.extend_from_slice(&[0; 28]); // digest or nonce, and header_crc, written by the caller
    bytes.extend_from_slice(&meta);
    Ok(bytes)
}

fn with_crc(mut bytes: Vec<u8>) -> Vec<u8> {
    let crc = crc32fast::hash(&bytes[..54]);
    bytes[54..58].copy_from_slice(&crc.to_le_bytes());
    bytes
}

/// Verifies the whole container and splits it into header, metadata and payload.
pub(crate) fn split(bytes: &[u8]) -> Result<(Header, &[u8], &[u8])> {
    let (header, meta_len) = parse_header(bytes)?;
    if bytes[5] & FLAG_ENCRYPTED != 0 {
        return Err(Error::DecryptFailed);
    }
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
    if bytes[4] != CONTAINER_VERSION || flags & !(FLAG_COMPRESSION | FLAG_ENCRYPTED) != 0 {
        return Err(Error::UnsupportedContainer);
    }
    let format = Format::from_code(bytes[6])?;
    let compression = Compression::from_code(flags & FLAG_COMPRESSION)?;
    let header = Header {
        format,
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

/// Rejects the payloads `decompress` would reject with the same `limit`, reusing `payload` when
/// uncompressed.
fn compress_owned(compression: Compression, payload: Vec<u8>, limit: usize) -> Result<Vec<u8>> {
    if payload.len() > limit {
        return Err(Error::PayloadTooLarge { limit });
    }
    match compression {
        Compression::None => Ok(payload),
        _ => compress(compression, &payload, limit),
    }
}

/// Rejects the payloads `decompress` would reject with the same `limit`, borrowing `payload` when
/// uncompressed.
fn compress_cow<'a>(
    compression: Compression,
    payload: &'a [u8],
    limit: usize,
) -> Result<Cow<'a, [u8]>> {
    if payload.len() > limit {
        return Err(Error::PayloadTooLarge { limit });
    }
    match compression {
        Compression::None => Ok(Cow::Borrowed(payload)),
        _ => compress(compression, payload, limit).map(Cow::Owned),
    }
}

/// Rejects the payloads `decompress` would reject with the same `limit`.
fn compress(compression: Compression, payload: &[u8], limit: usize) -> Result<Vec<u8>> {
    if payload.len() > limit {
        return Err(Error::PayloadTooLarge { limit });
    }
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

fn decompress_cow<'a>(
    compression: Compression,
    payload: &'a [u8],
    limit: usize,
) -> Result<Cow<'a, [u8]>> {
    match compression {
        Compression::None if payload.len() > limit => Err(Error::PayloadTooLarge { limit }),
        Compression::None => Ok(Cow::Borrowed(payload)),
        _ => decompress(compression, payload, limit).map(Cow::Owned),
    }
}

/// Checks that `payload` decompresses within `limit` without retaining the uncompressed bytes.
fn verify_decompressed(compression: Compression, payload: &[u8], limit: usize) -> Result<()> {
    match compression {
        Compression::None if payload.len() > limit => Err(Error::PayloadTooLarge { limit }),
        Compression::None => Ok(()),
        Compression::Fast => drain_limited(FrameDecoder::new(payload), limit),
        #[cfg(feature = "zstd")]
        Compression::Small => {
            let decoder = zstd::Decoder::with_buffer(payload);
            drain_limited(decoder.map_err(|e| Error::Decode(e.to_string()))?, limit)
        }
    }
}

fn drain_limited(mut reader: impl Read, limit: usize) -> Result<()> {
    let mut buf = [0u8; 16 * 1024];
    let mut total = 0usize;
    loop {
        let max_read = (limit - total).saturating_add(1).min(buf.len());
        match reader.read(&mut buf[..max_read]) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                total += n;
                if total > limit {
                    return Err(Error::PayloadTooLarge { limit });
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Decode(e.to_string())),
        }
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
