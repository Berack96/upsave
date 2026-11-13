# upsave file format

Byte-by-byte specification of the binary container, version 1. All integers are little-endian.

## Layout

| Offset | Field | Type | Content |
|---|---|---|---|
| 0 | `magic` | `[u8; 4]` | `b"UPSV"` |
| 4 | `container_version` | `u8` | `1` |
| 5 | `flags` | `u8` | bits 0-1 compression: `0` none, `1` LZ4 frame, `2` zstd frame. Bit 2: encrypted payload. Other bits: `0` |
| 6 | `format` | `u8` | `0` binary (`postcard`) |
| 7 | `key_id` | `u8` | Key that encrypted the payload; `0` if not encrypted |
| 8 | `schema_version` | `u16` | Number of the migration the file was written with |
| 10 | `meta_len` | `u32` | Length of the metadata in bytes |
| 14 | `schema_hash` | `[u8; 16]` | Truncated hash of the schema of `schema_version` |
| 30 | `digest` | `[u8; 24]` | xxh3-64 of bytes `58..` (metadata + payload), then 16 zero bytes |
| 54 | `header_crc` | `u32` | CRC32 (IEEE) of bytes `0..54` |
| 58 | `meta` | `meta_len` bytes | Metadata, always in clear and uncompressed |
| 58 + `meta_len` | `payload` | rest of the file | Game state serialized with `postcard`, then compressed |

## Metadata

`postcard` encoding of this fixed structure, in this order. It is never migrated: changing it means a
new `container_version`.

| Field | Type |
|---|---|
| `slot_name` | string |
| `saved_at` | `u64`, Unix time in seconds set by the game |
| `play_time_secs` | `u64` |
| `fields` | map string → string, sorted by key |
| `screenshot` | optional bytes |

## Writing

1. Serialize the state with `postcard`.
2. Compress it with the compression of `flags`: LZ4 or zstd in their standard frame format, so
   `lz4 -d` and `zstd -d` decompress an extracted payload.
3. Write header, metadata and payload, then the digest, then `header_crc`.

For the same input the bytes are the same.

## Reading

Each check runs before the next one, so a corrupted file never reaches the decompressor or the
deserializer.

| Check | Error |
|---|---|
| The file starts with `magic` | `WrongMagic` |
| The file has the 58 bytes of the header and `header_crc` matches | `HeaderCorrupted` |
| `container_version`, `format`, compression and the other bits of `flags` are known (zstd needs the `zstd` cargo feature) | `UnsupportedContainer` |
| The payload is not encrypted (this version has no keys) | `DecryptFailed` |
| `meta_len` fits in the file and `digest` matches | `DigestMismatch` |
| The uncompressed payload is at most `Limits::max_payload` bytes, 256 MiB by default | `PayloadTooLarge` |
| Metadata and payload decode as the expected types | `Decode` |

The slot list reads only the header and the metadata (`read_meta`): it checks `header_crc` but not
the digest, which needs the payload.

Replacing the metadata (`replace_meta`, `save_meta` on a file) writes the same payload bytes behind
the new header and metadata, with the digest computed again.

## Schema

`schema.json` describes the payload of one version. Its hash, written in `schema_hash`, is the
BLAKE3 of the canonical form truncated to 16 bytes: the same JSON, compact, with the named types
sorted by name and the fields in their declared order.

```json
{
  "root": { "ref": "Player" },
  "types": {
    "Player": { "struct": [
      { "name": "name", "type": "string" },
      { "name": "inventory", "type": { "list": "u32" } },
      { "name": "pet", "type": { "option": { "ref": "Pet" } } },
      { "name": "stats", "type": { "map": ["string", "f32"] } }
    ] },
    "Pet": { "enum": [
      { "name": "None", "fields": [] },
      { "name": "Cat", "fields": [{ "name": "lives", "type": "u8" }] }
    ] }
  }
}
```

- Primitives: `bool`, `u8` `u16` `u32` `u64`, `i8` `i16` `i32` `i64`, `f32` `f64`, `string`.
- Godot value types, encoded as their `f32` components in order: `vector2` (x, y), `vector3`,
  `vector4` and `quaternion` (x, y, z, w), `color` (r, g, b, a), `rect2` (position x, y, size x, y);
  `string_name` is encoded as a `string`.
- `{"option": T}`, `{"list": T}`, `{"map": [K, V]}` with `K` a `bool`, an integer or a `string`,
  `{"ref": "Name"}` for a struct or enum of `types`. An option cannot directly contain another.
- The variants of a tuple enum name their fields `"0"`, `"1"`…

The payload of a schema is the `postcard` encoding of the Rust types it describes: integers of more
than one byte as varints (signed ones zigzag first), `f32`/`f64` little-endian, strings, lists and
maps prefixed by their length, maps sorted by key, options as `0` or `1` followed by the value,
enums as the varint index of the variant followed by its fields, structs as their fields in order.
Lists, maps and named types nested more than 128 deep are rejected, when reading and when
writing.

## Migrations

`decode_dynamic` and `load_dynamic` read a file of any version and bring it to the latest one:

| Check | Error |
|---|---|
| The checks of [Reading](#reading) | as above |
| The decoded values take roughly at most `Limits::max_payload` bytes of memory: each value counts about 56 bytes, so a payload of a few MiB of small values can reach the 256 MiB default | `PayloadTooLarge` |
| `schema_version` is not newer than the latest migration | `FutureSchema` |
| The chain has a migration for `schema_version` | `MissingMigration` |
| `schema_hash` is the hash of the snapshot of `schema_version` | `SchemaMismatch` |
| No migration of the chain loses data, or `allow_destructive` is set | `DestructiveMigrationBlocked` |
| Each migration succeeds and returns a value of its schema | `MigrationFailed` |

Before a migration, `load_dynamic` copies the file to `<name>.v<version>.bak`; with `rewrite` it
then writes the file again at the latest version, with the same compression and metadata.

## Files on disk

- Writes are atomic: the bytes go to `<name>.tmp` in the same folder, which is synced and renamed
  onto the file. Two writes to the same file must not run at the same time: they share `<name>.tmp`.
- With backups enabled, before each write the previous file is copied to `<name>.bak1`, and the
  older ones move to `<name>.bak2` … `<name>.bakN`; the oldest is dropped. A previous file that
  fails the checks is not kept as a backup.
- If the file is missing or does not load, `load_or_recover` tries `<name>.bak1` … `<name>.bakN`
  in order and returns the first one that loads. A file over the size limit is not replaced by a
  backup: it gives `PayloadTooLarge`.

## Golden files

`tests/golden/v1-*.sav` are files written by container version 1, one per compression, and
`v1-player.sav` a file of version 1 of the schemas in `tests/golden/migrations/`. The tests check
that they still load.
