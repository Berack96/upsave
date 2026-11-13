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
| The decompressed payload is at most `Limits::max_payload` bytes, 256 MiB by default | `PayloadTooLarge` |
| Metadata and payload decode as the expected types | `Decode` |

The slot list reads only the header and the metadata (`read_meta`): it checks `header_crc` but not
the digest, which needs the payload.

Replacing the metadata (`replace_meta`, `save_meta` on a file) writes the same payload bytes behind
the new header and metadata, with the digest computed again.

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

`tests/golden/v1-*.sav` are files written by container version 1, one per compression. The tests
check that they still load.
