use std::io::{self, Read, Write};

use upsave_core::{
    Compression, DEFAULT_MAX_PAYLOAD, Error, HEADER_LEN, Header, Limits, Meta, Source, decode,
    decode_with, encode, load_or_recover_with, write_atomic,
};

fn compressions() -> Vec<Compression> {
    vec![
        Compression::None,
        Compression::Fast,
        #[cfg(feature = "zstd")]
        Compression::Small,
    ]
}

fn value() -> Vec<u8> {
    vec![1; 1000]
}

fn file(compression: Compression) -> Vec<u8> {
    let header = Header {
        compression,
        ..Header::default()
    };
    encode(&value(), &Meta::default(), &header).unwrap()
}

/// Size of the payload of `value()` once decompressed.
fn payload_len() -> usize {
    postcard::to_stdvec(&value()).unwrap().len()
}

#[test]
fn default_limit_is_256_mib() {
    assert_eq!(DEFAULT_MAX_PAYLOAD, 256 * 1024 * 1024);
    assert_eq!(Limits::default().max_payload, DEFAULT_MAX_PAYLOAD);
}

#[test]
fn payload_at_the_limit_loads() {
    for compression in compressions() {
        let limits = Limits {
            max_payload: payload_len(),
        };
        let loaded = decode_with::<Vec<u8>>(&file(compression), &limits).unwrap();
        assert_eq!(loaded.value, value(), "{compression:?}");
    }
}

#[test]
fn payload_one_byte_over_the_limit_is_rejected() {
    for compression in compressions() {
        let limit = payload_len() - 1;
        let limits = Limits { max_payload: limit };
        let result = decode_with::<Vec<u8>>(&file(compression), &limits);
        assert!(
            matches!(result, Err(Error::PayloadTooLarge { limit: l }) if l == limit),
            "{compression:?}: {result:?}"
        );
    }
}

/// A valid container whose LZ4 payload expands to `len` zero bytes, built without holding them.
fn zeros_file(len: u64) -> Vec<u8> {
    let mut encoder = lz4_flex::frame::FrameEncoder::new(Vec::new());
    io::copy(&mut io::repeat(0).take(len), &mut encoder).unwrap();
    encoder.flush().unwrap();
    let payload = encoder.finish().unwrap();

    let mut bytes = encode(&(), &Meta::default(), &Header::default()).unwrap();
    let meta_len = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    bytes.truncate(HEADER_LEN + meta_len);
    bytes.extend_from_slice(&payload);
    let digest = xxhash_rust::xxh3::xxh3_64(&bytes[HEADER_LEN..]);
    bytes[30..38].copy_from_slice(&digest.to_le_bytes());
    let crc = crc32fast::hash(&bytes[..54]);
    bytes[54..58].copy_from_slice(&crc.to_le_bytes());
    bytes
}

#[test]
fn decode_applies_the_default_limit() {
    let bytes = zeros_file(DEFAULT_MAX_PAYLOAD as u64 + 1);
    assert!(bytes.len() < 10 * 1024 * 1024, "the crafted file is small");
    let result = decode::<Vec<u8>>(&bytes);
    assert!(
        matches!(result, Err(Error::PayloadTooLarge { limit }) if limit == DEFAULT_MAX_PAYLOAD),
        "{result:?}"
    );
}

#[test]
fn load_or_recover_with_applies_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    write_atomic(&path, &file(Compression::Fast)).unwrap();

    let small = Limits {
        max_payload: payload_len() - 1,
    };
    let result = load_or_recover_with::<Vec<u8>>(&path, 0, &small);
    assert!(
        matches!(result, Err(Error::PayloadTooLarge { .. })),
        "{result:?}"
    );

    let enough = Limits {
        max_payload: payload_len(),
    };
    let (loaded, source) = load_or_recover_with::<Vec<u8>>(&path, 0, &enough).unwrap();
    assert_eq!((loaded.value, source), (value(), Source::Main));
}

#[test]
fn a_file_over_the_limit_is_not_replaced_by_an_older_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let small = encode(&vec![1u8; 10], &Meta::default(), &Header::default()).unwrap();
    upsave_core::write_with_backups(&path, &small, 1).unwrap();
    upsave_core::write_with_backups(&path, &file(Compression::Fast), 1).unwrap();

    let limits = Limits {
        max_payload: payload_len() - 1,
    };
    let result = load_or_recover_with::<Vec<u8>>(&path, 1, &limits);
    assert!(
        matches!(result, Err(Error::PayloadTooLarge { .. })),
        "{result:?}"
    );
}
