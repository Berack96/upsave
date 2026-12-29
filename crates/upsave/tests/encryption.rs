#![cfg(feature = "encrypt")]

use std::fs;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, Format, Header, KeyRing, Limits, Meta, Source, backup_path, decode,
    decode_encrypted, encode, encode_encrypted, load_or_recover_encrypted, read_meta, replace_meta,
    replace_meta_encrypted, save_meta_encrypted, write_with_backups, write_with_backups_encrypted,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct State {
    name: String,
    inventory: Vec<u32>,
    hp: i64,
}

fn state() -> State {
    State {
        name: "Ada".into(),
        inventory: (0..300).collect(),
        hp: -7,
    }
}

fn meta() -> Meta {
    Meta {
        slot_name: "Game 1".into(),
        saved_at: 1_763_000_000,
        fields: [("level".to_string(), "Forest".to_string())].into(),
        ..Meta::default()
    }
}

fn header(format: Format, compression: Compression) -> Header {
    Header {
        format,
        compression,
        schema_version: 3,
        schema_hash: [0xAB; 16],
    }
}

fn keys() -> KeyRing {
    KeyRing::new(1, [1; 32])
}

fn file() -> Vec<u8> {
    encode_encrypted(
        &state(),
        &meta(),
        &header(Format::Binary, Compression::Fast),
        &keys(),
    )
    .unwrap()
}

fn load(bytes: &[u8], keys: &KeyRing) -> upsave::Result<upsave::Loaded<State>> {
    decode_encrypted(bytes, keys, &Limits::default())
}

fn meta_len(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize
}

fn fix_crc(bytes: &mut [u8]) {
    let crc = crc32fast::hash(&bytes[..54]);
    bytes[54..58].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn same_state_round_trips_encrypted_in_all_formats() {
    let formats = [
        Format::Binary,
        Format::Json,
        #[cfg(feature = "ron")]
        Format::Ron,
        #[cfg(feature = "msgpack")]
        Format::MessagePack,
        #[cfg(feature = "toml")]
        Format::Toml,
    ];
    for format in formats {
        for compression in [Compression::None, Compression::Fast] {
            let header = header(format, compression);
            let bytes = encode_encrypted(&state(), &meta(), &header, &keys()).unwrap();
            let loaded = load(&bytes, &keys()).unwrap();
            assert_eq!(loaded.header, header);
            assert_eq!(loaded.meta, meta());
            assert_eq!(loaded.value, state());
        }
    }
}

#[test]
fn encrypted_file_uses_the_binary_container_with_flag_and_key_id() {
    let bytes = encode_encrypted(
        &state(),
        &meta(),
        &header(Format::Json, Compression::None),
        &KeyRing::new(7, [1; 32]),
    )
    .unwrap();
    assert_eq!(&bytes[..4], b"UPSV");
    assert_eq!(bytes[5], 0b100, "encrypted, not compressed");
    assert_eq!(bytes[6], 1, "JSON");
    assert_eq!(bytes[7], 7, "key_id");
    let payload = &bytes[58 + meta_len(&bytes)..];
    assert!(!payload.windows(3).any(|w| w == b"Ada"), "payload in clear");
}

#[test]
fn nonce_is_new_at_every_write() {
    assert_ne!(file()[30..54], file()[30..54]);
}

#[test]
fn metadata_stays_readable_without_the_key() {
    let (header, meta) = read_meta(file().as_slice()).unwrap();
    assert_eq!(header, self::header(Format::Binary, Compression::Fast));
    assert_eq!(meta, self::meta());
}

#[test]
fn wrong_or_missing_key_gives_decrypt_failed() {
    let bytes = file();
    for keys in [KeyRing::new(1, [2; 32]), KeyRing::new(2, [1; 32])] {
        assert!(matches!(load(&bytes, &keys), Err(Error::DecryptFailed)));
    }
    assert!(matches!(decode::<State>(&bytes), Err(Error::DecryptFailed)));
    assert!(matches!(
        replace_meta(&bytes, &meta()),
        Err(Error::DecryptFailed)
    ));
}

#[test]
fn file_of_an_old_key_loads_and_is_saved_with_the_new_one() {
    let ring = KeyRing::new(2, [2; 32]).old(1, [1; 32]);
    let loaded = load(&file(), &ring).unwrap();
    assert_eq!(loaded.value, state());

    let saved = encode_encrypted(&loaded.value, &loaded.meta, &loaded.header, &ring).unwrap();
    assert_eq!(saved[7], 2, "key_id");
    assert_eq!(
        load(&saved, &KeyRing::new(2, [2; 32])).unwrap().value,
        state()
    );
    assert!(matches!(load(&saved, &keys()), Err(Error::DecryptFailed)));
}

#[test]
fn replace_meta_encrypted_rejects_a_file_not_encrypted() {
    let bytes = encode(&state(), &meta(), &Header::default()).unwrap();
    let result = replace_meta_encrypted(&bytes, &meta(), &keys(), &Limits::default());
    assert!(matches!(result, Err(Error::DecryptFailed)), "{result:?}");
}

#[test]
fn old_key_does_not_replace_the_current_one() {
    let ring = KeyRing::new(1, [1; 32]).old(1, [9; 32]);
    let bytes = encode_encrypted(&state(), &meta(), &Header::default(), &ring).unwrap();
    assert_eq!(load(&bytes, &keys()).unwrap().value, state());
}

#[test]
fn unencrypted_file_loads_with_keys() {
    for format in [Format::Binary, Format::Json] {
        let header = header(format, Compression::Fast);
        let bytes = encode(&state(), &meta(), &header).unwrap();
        assert_eq!(load(&bytes, &keys()).unwrap().value, state());
    }
}

#[test]
fn altered_metadata_byte_is_rejected() {
    let bytes = file();
    for at in 58..58 + meta_len(&bytes) {
        let mut altered = bytes.clone();
        altered[at] ^= 0x01;
        let result = load(&altered, &keys());
        assert!(
            matches!(result, Err(Error::DecryptFailed)),
            "byte {at}: {result:?}"
        );
    }
}

#[test]
fn altered_payload_or_header_field_is_rejected() {
    let bytes = file();
    let mut payload = bytes.clone();
    *payload.last_mut().unwrap() ^= 0x01;
    let mut version = bytes.clone();
    version[8] ^= 0x01;
    fix_crc(&mut version);
    for altered in [payload, version] {
        let result = load(&altered, &keys());
        assert!(matches!(result, Err(Error::DecryptFailed)), "{result:?}");
    }
}

#[test]
fn save_meta_on_an_encrypted_file_keeps_it_loadable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let bytes = file();
    fs::write(&path, &bytes).unwrap();
    let new_meta = Meta {
        slot_name: "Renamed".into(),
        ..meta()
    };

    save_meta_encrypted(&path, &new_meta, &keys(), &Limits::default()).unwrap();
    let saved = fs::read(&path).unwrap();
    assert_ne!(saved[30..54], bytes[30..54], "new nonce");
    let loaded = load(&saved, &keys()).unwrap();
    assert_eq!(loaded.meta, new_meta);
    assert_eq!(loaded.value, state());
}

#[test]
fn encrypted_file_is_kept_as_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let first = file();
    write_with_backups(&path, &first, 1).unwrap();
    write_with_backups(&path, &file(), 1).unwrap();
    assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), first);
}

#[test]
fn corrupted_encrypted_file_is_recovered_from_its_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    write_with_backups(&path, &file(), 1).unwrap();
    write_with_backups(&path, &file(), 1).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&path, bytes).unwrap();

    let (loaded, source) =
        load_or_recover_encrypted::<State>(&path, 1, &keys(), &Limits::default()).unwrap();
    assert_eq!(source, Source::Backup(1));
    assert_eq!(loaded.value, state());
}

#[test]
fn a_damaged_encrypted_file_does_not_replace_a_good_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let limits = Limits::default();
    let save = |bytes: &[u8]| write_with_backups_encrypted(&path, bytes, 1, &keys(), &limits);
    let good = file();
    save(&good).unwrap();
    save(&file()).unwrap();
    let mut damaged = fs::read(&path).unwrap();
    damaged.pop();
    fs::write(&path, &damaged).unwrap();

    let new = file();
    save(&new).unwrap();
    assert_eq!(fs::read(&path).unwrap(), new);
    assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), good);
    assert_eq!(
        fs::read(dir.path().join("slot1.sav.key1.bak")).unwrap(),
        damaged
    );
    save(&file()).unwrap();
    assert_eq!(
        fs::read(backup_path(&path, 1)).unwrap(),
        new,
        "rotates again"
    );
}

#[test]
fn a_file_of_a_missing_key_is_kept_apart_from_the_backups() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let limits = Limits::default();
    let other = KeyRing::new(2, [2; 32]);
    let (good, unknown) = (file(), file());
    for write_with_other_key in [true, false] {
        fs::write(&path, &unknown).unwrap();
        fs::write(backup_path(&path, 1), &good).unwrap();
        let clear = encode(&state(), &meta(), &header(Format::Json, Compression::Fast)).unwrap();
        match write_with_other_key {
            true => write_with_backups_encrypted(&path, &clear, 1, &other, &limits).unwrap(),
            false => write_with_backups(&path, &clear, 1).unwrap(),
        }
        assert_eq!(fs::read(&path).unwrap(), clear);
        assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), good);
        let apart = dir.path().join("slot1.sav.key1.bak");
        assert_eq!(fs::read(&apart).unwrap(), unknown);
        fs::remove_file(apart).unwrap();
    }
}

#[test]
fn the_first_file_kept_apart_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let other = KeyRing::new(2, [2; 32]);
    let files = [file(), file(), file()];
    for unknown in &files {
        fs::write(&path, unknown).unwrap();
        write_with_backups_encrypted(&path, &file(), 1, &other, &Limits::default()).unwrap();
    }
    let read = |name: &str| fs::read(dir.path().join(name)).unwrap();
    assert_eq!(read("slot1.sav.key1.bak"), files[0]);
    assert_eq!(read("slot1.sav.key1.bak2"), files[2]);
}
