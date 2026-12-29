# upsave file format

Byte-by-byte specification of the binary container, version 1, and of the text document used by
the text formats. All integers are little-endian.

## Layout

| Offset | Field | Type | Content |
|---|---|---|---|
| 0 | `magic` | `[u8; 4]` | `b"UPSV"` |
| 4 | `container_version` | `u8` | `1` |
| 5 | `flags` | `u8` | bits 0-1 compression: `0` none, `1` LZ4 frame, `2` zstd frame. Bit 2: encrypted payload. Other bits: `0` |
| 6 | `format` | `u8` | `0` binary (`postcard`), `1` JSON, `2` RON, `3` MessagePack (named fields), `4` TOML. RON, MessagePack and TOML need the cargo features `ron`, `msgpack`, `toml` |
| 7 | `key_id` | `u8` | Key that encrypted the payload; `0` if not encrypted |
| 8 | `schema_version` | `u16` | Number of the migration the file was written with |
| 10 | `meta_len` | `u32` | Length of the metadata in bytes |
| 14 | `schema_hash` | `[u8; 16]` | Truncated hash of the schema of `schema_version` |
| 30 | `digest` / `nonce` | `[u8; 24]` | Not encrypted: xxh3-64 of bytes `58..` (metadata + payload), then 16 zero bytes. Encrypted: the XChaCha20-Poly1305 nonce |
| 54 | `header_crc` | `u32` | CRC32 (IEEE) of bytes `0..54` |
| 58 | `meta` | `meta_len` bytes | Metadata, always in clear and uncompressed |
| 58 + `meta_len` | `payload` | rest of the file | Game state serialized with `format`, then compressed, then encrypted |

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

1. Serialize the state with `format`.
2. Compress it with the compression of `flags`: LZ4 or zstd in their standard frame format, so
   `lz4 -d` and `zstd -d` decompress an extracted payload.
3. Write header, metadata and payload, then the digest, then `header_crc`.

For the same input the bytes are the same.

Writing applies `Limits::max_payload` as reading does, so what is saved loads with the same limits:
data over it gives `PayloadTooLarge` and nothing is written. The limit counts the uncompressed
payload, or the whole text of a text document, and with a schema (`encode_saveable`,
`encode_dynamic`, `load_dynamic` with `rewrite`, `migrate_folder`) also the memory of the decoded
values. The functions without a `limits` argument use the default one. `replace_meta` and `save_meta`
have no schema, so they check only the size: they can rewrite the metadata of a file whose values
take too much memory to load.

## Encryption

With the `encrypt` cargo feature, `encode_encrypted` encrypts the compressed payload with
XChaCha20-Poly1305, with the current key of the `KeyRing`, whose id goes in `key_id`, and a random
nonce at every write. The associated data is bytes `0..30` of the header followed by the metadata,
so a change to either makes decryption fail. An encrypted file always uses this container, whatever
its format. `decode_encrypted` decrypts with the key of the ring whose id is `key_id`, and also reads
files that are not encrypted, so a game can turn encryption on without a migration: a file not
encrypted can therefore replace an encrypted one unnoticed, there is no protection against the
downgrade.

The key is inside the game, so an expert can extract it and then read or forge the saves:
encryption stops casual editing, not a determined player.

## Text formats

Not encrypted, a JSON, RON or TOML file is a text document instead of the container, so the
uncompressed file is readable in an editor:

```json
{
  "upsave": {
    "container_version": 2,
    "format": 1,
    "schema_version": 3,
    "schema_hash": "<32 hex digits>",
    "digest": "<16 hex digits>"
  },
  "meta": { "slot_name": "Game 1", "...": "...", "screenshot": "<base64>" },
  "data": { "...": "..." }
}
```

`container_version` is `2` in JSON and `1` in RON and TOML; the binary container has its own, `1`.
JSON files of version 1 are still read, and anything that writes them again (`save_meta`, a
migration with `rewrite`) writes version 2.

`digest` is the xxh3-64 of the canonical text of the document, which covers the other fields of
`upsave` too:

| Format | Canonical text |
|---|---|
| JSON, version 2 or later; RON | The text without the whitespace outside strings (and chars), with an empty `digest` (`""`). Only spacing changes do not alter it: another order of the keys or another spelling of a number does, and comments in RON |
| TOML; JSON, version 1 | The document read without its types and written as compact JSON with sorted keys, without `digest` |

The first does not read the numbers, so it does not depend on how a parser rounds them. The second
does: a version 1 JSON file with some `f64` gives `DigestMismatch` in a game where a crate enables
the `float_roundtrip` feature of `serde_json`. A later version of the JSON document keeps the
digest of version 2, so that a newer file is told from a damaged one.

In JSON `screenshot` is a base64 string (RFC 4648, with padding), `null` if missing; a list of
numbers, as in version 1, is read too. In RON and TOML it is a list of numbers.

With compression, the whole document is compressed in the standard frame of the compressor. The
reader recognizes the file from its first bytes: `UPSV` is the container, the LZ4 frame
(`04 22 4D 18`) or zstd (`28 B5 2F FD`) magic a compressed document; then the first character of the
text gives the format: `{` JSON, `(` RON, `[` TOML.

| Check | Error |
|---|---|
| The text, decompressed, is at most `Limits::max_payload` bytes | `PayloadTooLarge` |
| The text starts as one of the formats | `WrongMagic` |
| The file decompresses and the text parses: anything else counts as corrupted | `DigestMismatch` |
| The document has a valid `upsave` object | `WrongMagic` |
| `digest` matches | `DigestMismatch` |
| `container_version` and `format` are known and `format` matches the text | `UnsupportedContainer` |
| `schema_hash` is 32 hex digits | `HeaderCorrupted` |
| Metadata and state decode as the expected types | `Decode` |

`read_meta` reads a text file whole, up to `Limits::max_payload`. The migrations (`decode_dynamic`, `load_dynamic`) work on the
formats binary and JSON, in the container or as a text document; the others give
`UnsupportedContainer`.

`data` is what `serde` writes for the Rust types of the schema: Godot value types are lists of their
components, map keys are strings, an enum is the name of its variant or `{"Variant": content}`.
JSON has no infinite or NaN numbers: `encode_dynamic_with` gives `Encode` for them. Finite numbers
come back exactly as they were, but for one: `serde` holds the numbers of untagged enums and
flattened fields as `f64`, and there the `f32` `7.038531e-26` changes in its last bit. JSON nested more than 127 levels, document included, gives `Encode`
in the typed functions, which could not read it back; dynamic values have only the limit of
[Schema](#schema).

## Reading

Each check runs before the next one, so a corrupted file never reaches the decompressor or the
deserializer.

| Check | Error |
|---|---|
| The file starts with `magic` | `WrongMagic` |
| The file has the 58 bytes of the header and `header_crc` matches | `HeaderCorrupted` |
| `container_version`, `format`, compression and the other bits of `flags` are known (zstd needs the `zstd` cargo feature) | `UnsupportedContainer` |
| The payload is not encrypted, or (`decode_encrypted`) the key ring has `key_id` and the payload decrypts with it | `DecryptFailed` |
| Not encrypted: `meta_len` fits in the file and `digest` matches | `DigestMismatch` |
| The uncompressed payload is at most `Limits::max_payload` bytes, 256 MiB by default | `PayloadTooLarge` |
| Metadata and payload decode as the expected types | `Decode` |

The slot list reads only the header and the metadata (`read_meta`): of a container it checks
`header_crc` but not the digest, which needs the payload.

Replacing the metadata (`replace_meta`, `save_meta` on a file) writes the same payload bytes behind
the new header and metadata, with the digest computed again; a text document keeps the same data,
read without its types. On an encrypted file
(`replace_meta_encrypted`, `save_meta_encrypted`) the payload is decrypted and encrypted again with a
new nonce and the current key of the ring; a file not encrypted gives `DecryptFailed`.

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
then writes the file again at the latest version, with the same format, compression and metadata.
`encode_dynamic_encrypted`, `decode_dynamic_encrypted`, `load_dynamic_encrypted` and
`migrate_folder_encrypted` do the same with a key ring: they also read encrypted files, and every
file they write is encrypted by the current key. The backup stays as the original was.

## Files on disk

- Writes are atomic: the bytes go to `<name>.tmp` in the same folder, which is synced and renamed
  onto the file. Two writes to the same file must not run at the same time: they share `<name>.tmp`.
- With backups enabled, before each write the previous file is copied to `<name>.bak1`, and the
  older ones move to `<name>.bak2` … `<name>.bakN`; the oldest is dropped. A previous file that
  fails the checks is not kept as a backup.
- An encrypted previous file is checked by decrypting it (`write_with_backups_encrypted`, `save` in
  Godot). If no key of the ring decrypts it, it can be damaged or only need another key: it is
  copied to `<name>.key<id>.bak`, with the `key_id` it has, and the backups do not move. `write_with_backups` has no keys: it checks only the header of an encrypted
  file, and rotates it if the new file is encrypted too.
- A previous file over `Limits::max_payload` can be damaged too: it is copied to `<name>.large.bak`
  and the backups do not move.
- If `<name>.key<id>.bak` or `<name>.large.bak` already holds another file, it stays, and the new
  copy goes to `….bak2`, replacing an earlier one.
- If the file is missing or does not load, `load_or_recover` tries `<name>.bak1` … `<name>.bakN`
  in order and returns the first one that loads; `load_or_recover_encrypted` does the same with a
  key ring, for encrypted files. In Godot, a file encrypted with a key that is not in `keys` is not
  replaced by a backup: it gives `DecryptFailed`. A file over the size limit is not replaced by a
  backup: it gives `PayloadTooLarge`.

## Golden files

`tests/golden/v1-*.sav` are files written by container version 1, one per compression, and
`v1-player.sav` a file of version 1 of the schemas in `tests/golden/migrations/`. `v1-json-*.sav`
and `v1-godot-*.sav` are JSON documents of version 1, written from Rust types and by the Godot
addon. The tests check that they still load.
