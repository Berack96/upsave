//! What is written with some limits loads with the same limits, and nothing over them is written.

use std::collections::BTreeMap;
use std::fs;

use upsave::{
    Compression, Error, Format, Header, Limits, LoadOptions, Meta, Migration, Migrations, Result,
    Saveable, Schema, Type, TypeDef, Value, backup_path, decode_dynamic, decode_saveable,
    decode_with, encode, encode_dynamic, encode_dynamic_with, encode_saveable,
    encode_saveable_with, encode_with, load_dynamic, migrate_folder, read_meta_with,
    replace_meta_with, save_meta_with, verify_with, version_backup_path, write_with_backups_with,
};

type State = BTreeMap<String, Vec<u32>>;

fn state() -> State {
    (0..10)
        .map(|i| (format!("key {i}"), (0..i * 10).collect()))
        .collect()
}

fn meta() -> Meta {
    Meta {
        slot_name: "Slot 1".into(),
        screenshot: Some(vec![200; 50]),
        ..Meta::default()
    }
}

fn formats() -> Vec<Format> {
    vec![
        Format::Binary,
        Format::Json,
        #[cfg(feature = "ron")]
        Format::Ron,
        #[cfg(feature = "msgpack")]
        Format::MessagePack,
        #[cfg(feature = "toml")]
        Format::Toml,
    ]
}

fn compressions() -> Vec<Compression> {
    vec![
        Compression::None,
        Compression::Fast,
        #[cfg(feature = "zstd")]
        Compression::Small,
    ]
}

fn limits(max_payload: usize) -> Limits {
    Limits { max_payload }
}

fn options(max_payload: usize) -> LoadOptions {
    LoadOptions {
        limits: limits(max_payload),
        ..LoadOptions::default()
    }
}

/// Checks that `encode` accepts exactly the limits `load` accepts for the same data.
fn same_limit<T>(
    what: &str,
    bytes: &[u8],
    load: impl Fn(&[u8], usize) -> Result<T>,
    encode: impl Fn(usize) -> Result<Vec<u8>>,
) {
    let (mut rejected, mut smallest) = (0, 1_000_000);
    while smallest - rejected > 1 {
        let limit = (rejected + smallest) / 2;
        match load(bytes, limit) {
            Ok(_) => smallest = limit,
            Err(Error::PayloadTooLarge { .. }) => rejected = limit,
            Err(e) => panic!("{what}: {e}"),
        }
    }
    let written = encode(smallest).unwrap_or_else(|e| panic!("{what} at the limit: {e}"));
    assert!(load(&written, smallest).is_ok(), "{what} loads back");
    let over = encode(rejected);
    assert!(
        matches!(over, Err(Error::PayloadTooLarge { limit }) if limit == rejected),
        "{what} over the limit: {:?}",
        over.map(|b| b.len())
    );
}

/// Version 1 is a `State`; version 2 has every list ten times as long.
fn chain(latest: u16) -> Migrations {
    let grow = |old: Value| -> std::result::Result<Value, String> {
        let Value::Map(mut entries) = old else {
            return Err("not a map".into());
        };
        for (_, value) in &mut entries {
            if let Value::List(items) = value {
                *items = std::iter::repeat_n(items.clone(), 10).flatten().collect();
            }
        }
        Ok(Value::Map(entries))
    };
    let migration = |version: u16| Migration {
        version,
        name: format!("v{version}"),
        schema: State::schema(),
        destructive: false,
        migrate: (version > 1).then(|| Box::new(grow) as upsave::MigrateFn),
    };
    Migrations::new((1..=latest).map(migration).collect()).unwrap()
}

#[test]
fn the_typed_codec_writes_up_to_the_limit_of_reading() {
    for format in formats() {
        for compression in compressions() {
            let header = Header {
                format,
                compression,
                ..Header::default()
            };
            let what = format!("{format:?} {compression:?}");
            let bytes = encode(&state(), &meta(), &header).unwrap();
            same_limit(
                &what,
                &bytes,
                |bytes, max| decode_with::<State>(bytes, &limits(max)),
                |max| encode_with(&state(), &meta(), &header, &limits(max)),
            );
            #[cfg(feature = "encrypt")]
            {
                let keys = upsave::KeyRing::new(1, [7; 32]);
                let bytes = upsave::encode_encrypted(&state(), &meta(), &header, &keys).unwrap();
                same_limit(
                    &format!("{what} encrypted"),
                    &bytes,
                    |bytes, max| upsave::decode_encrypted::<State>(bytes, &keys, &limits(max)),
                    |max| {
                        let limits = limits(max);
                        upsave::encode_encrypted_with(&state(), &meta(), &header, &keys, &limits)
                    },
                );
            }
        }
    }
}

#[test]
fn the_paths_with_a_schema_write_up_to_the_limit_of_reading() {
    let chain = chain(1);
    for compression in compressions() {
        let bytes = encode_saveable(&state(), &meta(), compression, &chain).unwrap();
        same_limit(
            &format!("saveable {compression:?}"),
            &bytes,
            |bytes, max| decode_saveable::<State>(bytes, &chain, &options(max)),
            |max| encode_saveable_with(&state(), &meta(), compression, &chain, &limits(max)),
        );
        let value = decode_dynamic(&bytes, &chain, &LoadOptions::default())
            .unwrap()
            .value;
        // Long strings make the JSON text larger than the decoded values, short ones smaller.
        for meta in [
            meta(),
            Meta {
                screenshot: Some(vec![200; 20_000]),
                ..meta()
            },
        ] {
            for format in [Format::Binary, Format::Json] {
                let write = |max: usize| {
                    encode_dynamic_with(&value, &meta, format, compression, &chain, &limits(max))
                };
                same_limit(
                    &format!("dynamic {format:?} {compression:?}"),
                    &write(1_000_000).unwrap(),
                    |bytes, max| decode_dynamic(bytes, &chain, &options(max)),
                    write,
                );
                #[cfg(feature = "encrypt")]
                {
                    let keys = upsave::KeyRing::new(1, [7; 32]);
                    let write = |max: usize| {
                        upsave::encode_dynamic_encrypted(
                            &value,
                            &meta,
                            format,
                            compression,
                            &chain,
                            &keys,
                            &limits(max),
                        )
                    };
                    same_limit(
                        &format!("dynamic encrypted {format:?} {compression:?}"),
                        &write(1_000_000).unwrap(),
                        |bytes, max| {
                            upsave::decode_dynamic_encrypted(bytes, &chain, &options(max), &keys)
                        },
                        write,
                    );
                }
            }
        }
    }
}

#[test]
fn new_metadata_over_the_limit_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let large = Meta {
        slot_name: "x".repeat(5000),
        ..Meta::default()
    };
    for format in formats() {
        let header = Header {
            format,
            ..Header::default()
        };
        let bytes = encode(&state(), &meta(), &header).unwrap();
        same_limit(
            &format!("replace_meta {format:?}"),
            &replace_meta_with(&bytes, &large, &Limits::default()).unwrap(),
            |bytes, max| decode_with::<State>(bytes, &limits(max)),
            |max| replace_meta_with(&bytes, &large, &limits(max)),
        );
        #[cfg(feature = "encrypt")]
        {
            let keys = upsave::KeyRing::new(1, [7; 32]);
            let bytes = upsave::encode_encrypted(&state(), &meta(), &header, &keys).unwrap();
            same_limit(
                &format!("replace_meta {format:?} encrypted"),
                &bytes,
                |bytes, max| upsave::decode_encrypted::<State>(bytes, &keys, &limits(max)),
                |max| upsave::replace_meta_encrypted(&bytes, &large, &keys, &limits(max)),
            );
        }
    }
    let bytes = encode(
        &state(),
        &Meta::default(),
        &Header {
            format: Format::Json,
            compression: Compression::None,
            ..Header::default()
        },
    )
    .unwrap();
    fs::write(&path, &bytes).unwrap();
    let result = save_meta_with(&path, &large, &limits(bytes.len()));
    assert!(matches!(result, Err(Error::PayloadTooLarge { .. })));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_migrated_file_over_the_limit_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let backup = version_backup_path(&path, 1);
    let v1 = encode_saveable(&state(), &meta(), Compression::Fast, &chain(1)).unwrap();
    let value = decode_dynamic(&v1, &chain(1), &LoadOptions::default())
        .unwrap()
        .value;
    // Enough for version 1, not for version 2.
    let options = LoadOptions {
        rewrite: true,
        ..options(100_000)
    };
    for format in [Format::Binary, Format::Json] {
        let v1 = encode_dynamic_with(
            &value,
            &meta(),
            format,
            Compression::Fast,
            &chain(1),
            &options.limits,
        )
        .unwrap();
        fs::write(&path, &v1).unwrap();
        fs::write(&backup, b"an older backup").unwrap();
        let result = load_dynamic(&path, &chain(2), &options);
        assert!(
            matches!(result, Err(Error::PayloadTooLarge { limit: 100_000 })),
            "{format:?}"
        );
        for dry_run in [true, false] {
            let report = migrate_folder(dir.path(), &chain(2), &options, dry_run).unwrap();
            assert!(report.migrated.is_empty(), "{format:?} dry run {dry_run}");
            assert!(matches!(
                report.failed[..],
                [(_, Error::PayloadTooLarge { .. })]
            ));
        }
        assert_eq!(fs::read(&path).unwrap(), v1, "{format:?}");
        assert_eq!(fs::read(&backup).unwrap(), b"an older backup");
    }
}

#[test]
fn the_default_limit_applies_to_the_values_in_memory() {
    let schema = Vec::<bool>::schema();
    let migrations = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema,
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    // 6 MB of bools: within the default limit as bytes, far over it as values.
    let bools = vec![true; 6_000_000];
    let typed = encode_saveable(&bools, &meta(), Compression::Fast, &migrations);
    assert!(matches!(typed, Err(Error::PayloadTooLarge { .. })));
    let value = Value::List(vec![Value::Bool(true); 6_000_000]);
    let dynamic = encode_dynamic(&value, &meta(), Compression::Fast, &migrations);
    assert!(matches!(dynamic, Err(Error::PayloadTooLarge { .. })));
}

/// A `BTreeMap` cannot do it, a type with its own `Serialize` can.
#[test]
fn a_repeated_map_key_is_not_written() {
    struct Pairs(Vec<(&'static str, u32)>);
    impl Saveable for Pairs {
        fn describe(registry: &mut upsave::Registry) -> Type {
            BTreeMap::<String, u32>::describe(registry)
        }
    }
    impl serde::Serialize for Pairs {
        fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
            s.collect_map(self.0.iter().copied())
        }
    }
    let migrations = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: Pairs::schema(),
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    let encode = |pairs| encode_saveable(&Pairs(pairs), &meta(), Compression::Fast, &migrations);
    let bytes = encode(vec![("b", 1), ("aa", 2), ("a", 3)]).unwrap();
    let loaded = decode_saveable::<BTreeMap<String, u32>>(&bytes, &migrations, &options(10_000));
    assert_eq!(loaded.unwrap().value.len(), 3);
    let result = encode(vec![("b", 1), ("aa", 2), ("b", 3)]);
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn a_json_list_of_empty_structs_is_written_up_to_the_limit_of_reading() {
    let schema = Schema {
        root: Type::List(Box::new(Type::Ref("Empty".into()))),
        types: [("Empty".into(), TypeDef::Struct(vec![]))].into(),
    };
    let migrations = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema,
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    let value = Value::List(vec![Value::Struct(BTreeMap::new()); 50]);
    let write = |max: usize| {
        let (format, none) = (Format::Json, Compression::None);
        encode_dynamic_with(&value, &meta(), format, none, &migrations, &limits(max))
    };
    same_limit(
        "empty structs",
        &write(1_000_000).unwrap(),
        |bytes, max| decode_dynamic(bytes, &migrations, &options(max)),
        write,
    );
}

#[test]
fn metadata_and_checks_use_the_given_limits() {
    for compression in compressions() {
        let header = Header {
            format: Format::Json,
            compression,
            ..Header::default()
        };
        let bytes = encode(&state(), &meta(), &header).unwrap();
        same_limit(
            &format!("read_meta {compression:?}"),
            &bytes,
            |bytes, max| read_meta_with(bytes, &limits(max)),
            |max| encode_with(&state(), &meta(), &header, &limits(max)),
        );
        for max in [0, 1, 58, 100, bytes.len() / 2] {
            let result = read_meta_with(bytes.as_slice(), &limits(max));
            assert!(
                matches!(result, Err(Error::PayloadTooLarge { limit }) if limit == max),
                "{compression:?} {max}: {result:?}"
            );
        }
        same_limit(
            &format!("verify {compression:?}"),
            &bytes,
            |bytes, max| verify_with(bytes, &limits(max)),
            |max| encode_with(&state(), &meta(), &header, &limits(max)),
        );
        let header = Header {
            format: Format::Binary,
            ..header
        };
        same_limit(
            &format!("verify binary {compression:?}"),
            &encode(&state(), &meta(), &header).unwrap(),
            |bytes, max| verify_with(bytes, &limits(max)),
            |max| encode_with(&state(), &meta(), &header, &limits(max)),
        );
    }
}

#[test]
fn a_file_over_the_limit_is_kept_apart_from_the_backups() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let header = Header {
        format: Format::Json,
        ..Header::default()
    };
    let bytes = encode(&state(), &meta(), &header).unwrap();
    fs::write(&path, &bytes).unwrap();
    let small = encode(&State::new(), &meta(), &header).unwrap();
    fs::write(backup_path(&path, 1), &small).unwrap();
    write_with_backups_with(&path, &small, 1, &limits(2000)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), small);
    assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), small);
    let apart = dir.path().join("slot1.sav.large.bak");
    assert_eq!(fs::read(&apart).unwrap(), bytes);

    // Saving again after a failed write finds the same file: its copy is not written again.
    let old = std::time::SystemTime::UNIX_EPOCH;
    let file = fs::File::options().write(true).open(&apart).unwrap();
    file.set_modified(old).unwrap();
    fs::write(&path, &bytes).unwrap();
    write_with_backups_with(&path, &small, 1, &limits(2000)).unwrap();
    assert_eq!(fs::metadata(&apart).unwrap().modified().unwrap(), old);
    assert!(!dir.path().join("slot1.sav.large.bak2").exists());
}

#[test]
fn a_damaged_file_that_looks_too_large_does_not_replace_a_good_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    let backup = backup_path(&path, 1);
    let header = Header {
        format: Format::Json,
        compression: Compression::None,
        ..Header::default()
    };
    let good = encode(&State::new(), &meta(), &header).unwrap();
    let max = limits(good.len());
    fs::write(&backup, &good).unwrap();
    fs::write(&path, [good.as_slice(), b" "].concat()).unwrap();
    write_with_backups_with(&path, &good, 1, &max).unwrap();
    assert_eq!(fs::read(&backup).unwrap(), good, "JSON");

    #[cfg(feature = "encrypt")]
    {
        let keys = upsave::KeyRing::new(1, [7; 32]);
        let header = Header {
            format: Format::Binary,
            ..header
        };
        let state = vec![7u8; 1000];
        let good = upsave::encode_encrypted(&state, &meta(), &header, &keys).unwrap();
        let mut damaged = good.clone();
        damaged[0] ^= 1;
        fs::write(&backup, &good).unwrap();
        fs::write(&path, &damaged).unwrap();
        upsave::write_with_backups_encrypted(&path, &good, 1, &keys, &limits(1024)).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), good, "encrypted");
    }
}
