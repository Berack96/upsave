use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use upsave_core::{
    CONTAINER_VERSION, Compression, Error, HEADER_LEN, Header, MAGIC, Meta, decode, encode,
    read_meta, replace_meta,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct State {
    name: String,
    hp: i32,
    seed: u64,
    inventory: Vec<u32>,
    pet: Option<String>,
    stats: BTreeMap<String, f32>,
}

fn state() -> State {
    State {
        name: "Ada".into(),
        hp: -7,
        seed: 0xDEAD_BEEF_CAFE,
        inventory: (0..300).collect(),
        pet: Some("cat".into()),
        stats: [("speed".to_string(), 1.5), ("luck".to_string(), 0.25)].into(),
    }
}

fn meta() -> Meta {
    Meta {
        slot_name: "Game 1".into(),
        saved_at: 1_763_000_000,
        play_time_secs: 3_725,
        fields: [("level".to_string(), "Forest".to_string())].into(),
        screenshot: Some(vec![1, 2, 3, 4]),
    }
}

fn header(compression: Compression) -> Header {
    Header {
        compression,
        schema_version: 0x0203,
        schema_hash: core::array::from_fn(|i| i as u8 + 0xA0),
        ..Header::default()
    }
}

fn compressions() -> Vec<Compression> {
    vec![
        Compression::None,
        Compression::Fast,
        #[cfg(feature = "zstd")]
        Compression::Small,
    ]
}

fn flags_of(compression: Compression) -> u8 {
    match compression {
        Compression::None => 0,
        Compression::Fast => 1,
        #[cfg(feature = "zstd")]
        Compression::Small => 2,
    }
}

fn decompress(compression: Compression, payload: &[u8]) -> Vec<u8> {
    match compression {
        Compression::None => payload.to_vec(),
        Compression::Fast => {
            let mut out = Vec::new();
            lz4_flex::frame::FrameDecoder::new(payload)
                .read_to_end(&mut out)
                .unwrap();
            out
        }
        #[cfg(feature = "zstd")]
        Compression::Small => zstd::decode_all(payload).unwrap(),
    }
}

fn file(compression: Compression) -> Vec<u8> {
    encode(&state(), &meta(), &header(compression)).unwrap()
}

/// Rewrites the header checksum, so that only the field changed by the test is wrong.
fn fix_crc(bytes: &mut [u8]) {
    let crc = crc32fast::hash(&bytes[..54]);
    bytes[54..58].copy_from_slice(&crc.to_le_bytes());
}

fn meta_len(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize
}

#[test]
fn layout_follows_the_specification() {
    for compression in compressions() {
        let bytes = file(compression);
        let meta_bytes = postcard::to_stdvec(&meta()).unwrap();

        assert_eq!(HEADER_LEN, 58);
        assert_eq!(&bytes[0..4], b"UPSV");
        assert_eq!(MAGIC, *b"UPSV");
        assert_eq!(bytes[4], CONTAINER_VERSION);
        assert_eq!(bytes[4], 1);
        assert_eq!(bytes[5], flags_of(compression), "flags, not encrypted");
        assert_eq!(bytes[6], 0, "binary format");
        assert_eq!(bytes[7], 0, "key_id of a file not encrypted");
        assert_eq!(&bytes[8..10], &0x0203u16.to_le_bytes());
        assert_eq!(meta_len(&bytes), meta_bytes.len());
        assert_eq!(&bytes[14..30], &header(compression).schema_hash);

        let digest = xxhash_rust::xxh3::xxh3_64(&bytes[58..]);
        assert_eq!(&bytes[30..38], &digest.to_le_bytes());
        assert_eq!(&bytes[38..54], &[0; 16]);
        assert_eq!(&bytes[54..58], &crc32fast::hash(&bytes[..54]).to_le_bytes());

        let payload_at = 58 + meta_bytes.len();
        assert_eq!(&bytes[58..payload_at], meta_bytes.as_slice());
        let payload = decompress(compression, &bytes[payload_at..]);
        assert_eq!(payload, postcard::to_stdvec(&state()).unwrap());
    }
}

#[test]
fn round_trip_with_every_compression() {
    for compression in compressions() {
        let loaded = decode::<State>(&file(compression)).unwrap();
        assert_eq!(loaded.header, header(compression));
        assert_eq!(loaded.meta, meta());
        assert_eq!(loaded.value, state());
    }
}

#[test]
fn round_trip_with_empty_meta() {
    let bytes = encode(&state(), &Meta::default(), &Header::default()).unwrap();
    let loaded = decode::<State>(&bytes).unwrap();
    assert_eq!(loaded.header, Header::default());
    assert_eq!(loaded.meta, Meta::default());
    assert_eq!(loaded.value, state());
}

#[test]
fn default_compression_is_lz4() {
    assert_eq!(Compression::default(), Compression::Fast);
    assert_eq!(Header::default().compression, Compression::Fast);
}

#[test]
fn compression_shrinks_repetitive_data() {
    let big = vec![7u32; 10_000];
    let none = encode(&big, &Meta::default(), &header(Compression::None)).unwrap();
    for compression in compressions() {
        if compression != Compression::None {
            let small = encode(&big, &Meta::default(), &header(compression)).unwrap();
            assert!(small.len() * 4 < none.len(), "{compression:?}");
        }
    }
}

#[test]
fn encode_is_deterministic() {
    for compression in compressions() {
        assert_eq!(file(compression), file(compression));
    }
}

#[test]
fn altered_payload_byte_gives_digest_mismatch() {
    for compression in compressions() {
        let bytes = file(compression);
        let payload_at = 58 + meta_len(&bytes);
        for at in [payload_at, (payload_at + bytes.len()) / 2, bytes.len() - 1] {
            let mut altered = bytes.clone();
            altered[at] ^= 0x01;
            let result = decode::<State>(&altered);
            assert!(
                matches!(result, Err(Error::DigestMismatch)),
                "{compression:?} byte {at}: {result:?}"
            );
        }
    }
}

#[test]
fn altered_meta_byte_gives_digest_mismatch() {
    let mut bytes = file(Compression::Fast);
    bytes[58] ^= 0x01;
    assert!(matches!(
        decode::<State>(&bytes),
        Err(Error::DigestMismatch)
    ));
}

#[test]
fn altered_header_byte_gives_header_corrupted() {
    let bytes = file(Compression::Fast);
    for at in 4..HEADER_LEN {
        let mut altered = bytes.clone();
        altered[at] ^= 0x10;
        let result = decode::<State>(&altered);
        assert!(
            matches!(result, Err(Error::HeaderCorrupted)),
            "byte {at}: {result:?}"
        );
        let result = read_meta(altered.as_slice());
        assert!(
            matches!(result, Err(Error::HeaderCorrupted)),
            "read_meta, byte {at}: {result:?}"
        );
    }
}

#[test]
fn wrong_magic_is_rejected() {
    let mut bytes = file(Compression::Fast);
    bytes[0] = b'X';
    assert!(matches!(decode::<State>(&bytes), Err(Error::WrongMagic)));
    assert!(matches!(
        read_meta(bytes.as_slice()),
        Err(Error::WrongMagic)
    ));
    assert!(matches!(decode::<State>(b""), Err(Error::WrongMagic)));
    assert!(matches!(
        decode::<State>(b"{\"upsave\": {}}"),
        Err(Error::WrongMagic)
    ));
}

#[test]
fn file_shorter_than_header_gives_header_corrupted() {
    let bytes = file(Compression::Fast);
    for len in [4, 30, HEADER_LEN - 1] {
        let result = decode::<State>(&bytes[..len]);
        assert!(
            matches!(result, Err(Error::HeaderCorrupted)),
            "{len}: {result:?}"
        );
        let result = read_meta(&bytes[..len]);
        assert!(
            matches!(result, Err(Error::HeaderCorrupted)),
            "read_meta {len}: {result:?}"
        );
    }
}

#[test]
fn truncated_file_gives_digest_mismatch() {
    let bytes = file(Compression::Fast);
    let payload_at = 58 + meta_len(&bytes);
    for len in [bytes.len() - 1, payload_at, 60] {
        let result = decode::<State>(&bytes[..len]);
        assert!(
            matches!(result, Err(Error::DigestMismatch)),
            "{len}: {result:?}"
        );
    }
}

#[test]
fn meta_len_larger_than_file_is_rejected_without_allocating() {
    let mut bytes = file(Compression::Fast);
    bytes[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
    fix_crc(&mut bytes);
    assert!(matches!(
        decode::<State>(&bytes),
        Err(Error::DigestMismatch)
    ));
    // Only 8 bytes after the header: read_meta must not allocate `meta_len` bytes up front.
    let reader = bytes.as_slice().chain(io::repeat(0).take(8));
    assert!(matches!(read_meta(reader), Err(Error::DigestMismatch)));
}

#[test]
fn unknown_container_version_is_unsupported() {
    let mut bytes = file(Compression::Fast);
    bytes[4] = 2;
    fix_crc(&mut bytes);
    assert!(matches!(
        decode::<State>(&bytes),
        Err(Error::UnsupportedContainer)
    ));
    assert!(matches!(
        read_meta(bytes.as_slice()),
        Err(Error::UnsupportedContainer)
    ));
}

#[test]
fn unknown_format_is_unsupported() {
    let mut bytes = file(Compression::Fast);
    bytes[6] = 5;
    fix_crc(&mut bytes);
    assert!(matches!(
        decode::<State>(&bytes),
        Err(Error::UnsupportedContainer)
    ));
}

#[test]
fn unknown_flags_are_unsupported() {
    for flags in [0b0000_0011, 0b0000_1001, 0b1000_0001] {
        let mut bytes = file(Compression::Fast);
        bytes[5] = flags;
        fix_crc(&mut bytes);
        let result = decode::<State>(&bytes);
        assert!(
            matches!(result, Err(Error::UnsupportedContainer)),
            "{flags:#010b}: {result:?}"
        );
    }
}

#[cfg(not(feature = "zstd"))]
#[test]
fn zstd_without_the_feature_is_unsupported() {
    let mut bytes = file(Compression::Fast);
    bytes[5] = 2;
    fix_crc(&mut bytes);
    assert!(matches!(
        decode::<State>(&bytes),
        Err(Error::UnsupportedContainer)
    ));
}

#[test]
fn encrypted_file_without_key_fails_to_decrypt() {
    let mut bytes = file(Compression::Fast);
    bytes[5] |= 0b100;
    bytes[7] = 1;
    fix_crc(&mut bytes);
    assert!(matches!(decode::<State>(&bytes), Err(Error::DecryptFailed)));
}

#[test]
fn payload_of_another_type_gives_decode_error() {
    let bytes = encode(&(), &meta(), &Header::default()).unwrap();
    let result = decode::<State>(&bytes);
    assert!(matches!(result, Err(Error::Decode(_))), "{result:?}");
}

/// Fails any read past `limit` bytes.
struct Strict<'a> {
    data: &'a [u8],
    pos: usize,
    limit: usize,
}

impl Read for Strict<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let end = (self.pos + buf.len()).min(self.data.len());
        if end > self.limit {
            return Err(io::Error::other("read past the metadata"));
        }
        let n = end - self.pos;
        buf[..n].copy_from_slice(&self.data[self.pos..end]);
        self.pos = end;
        Ok(n)
    }
}

#[test]
fn read_meta_does_not_read_the_payload() {
    for compression in compressions() {
        let bytes = file(compression);
        let limit = 58 + meta_len(&bytes);
        let reader = Strict {
            data: &bytes,
            pos: 0,
            limit,
        };
        let (h, m) = read_meta(reader).unwrap();
        assert_eq!(h, header(compression));
        assert_eq!(m, meta());
    }
}

#[test]
fn read_meta_ignores_a_corrupted_payload() {
    let mut bytes = file(Compression::Fast);
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    let (_, m) = read_meta(bytes.as_slice()).unwrap();
    assert_eq!(m, meta());
}

#[test]
fn replace_meta_keeps_the_payload_bytes() {
    for compression in compressions() {
        let bytes = file(compression);
        let new_meta = Meta {
            slot_name: "A much longer slot name than before".into(),
            screenshot: None,
            ..meta()
        };
        let replaced = replace_meta(&bytes, &new_meta).unwrap();

        let old_payload = &bytes[58 + meta_len(&bytes)..];
        let new_payload = &replaced[58 + meta_len(&replaced)..];
        assert_eq!(old_payload, new_payload);
        assert_eq!(&bytes[..10], &replaced[..10]);
        assert_eq!(&bytes[14..30], &replaced[14..30]);

        let loaded = decode::<State>(&replaced).unwrap();
        assert_eq!(loaded.header, header(compression));
        assert_eq!(loaded.meta, new_meta);
        assert_eq!(loaded.value, state());
    }
}

#[test]
fn replace_meta_rejects_a_corrupted_file() {
    let mut bytes = file(Compression::Fast);
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    assert!(matches!(
        replace_meta(&bytes, &meta()),
        Err(Error::DigestMismatch)
    ));
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/golden/{name}"))
}

fn golden_files() -> Vec<(&'static str, Compression)> {
    vec![
        ("v1-none.sav", Compression::None),
        ("v1-lz4.sav", Compression::Fast),
        #[cfg(feature = "zstd")]
        ("v1-zstd.sav", Compression::Small),
    ]
}

#[test]
fn golden_v1_files_still_load() {
    for (name, compression) in golden_files() {
        let bytes = std::fs::read(golden(name)).unwrap();
        let loaded = decode::<State>(&bytes).unwrap();
        assert_eq!(loaded.header, header(compression), "{name}");
        assert_eq!(loaded.meta, meta(), "{name}");
        assert_eq!(loaded.value, state(), "{name}");
    }
}

/// Writes the golden files: only when the container format changes on purpose, with a new version.
#[test]
#[ignore]
fn bless_golden_files() {
    for (name, compression) in golden_files() {
        std::fs::write(golden(name), file(compression)).unwrap();
    }
}
