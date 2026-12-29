# upsave — Development plan

Save system for games with **versioned migrations like a database migrator**, but without a
database: every save file carries the version of its schema, and on load it is brought to the
latest version by applying the generated migrations in order.

It is used as a **Godot addon from GDScript**, as a **NuGet package from any C# project** (Godot
.NET, Unity, plain .NET), without writing Rust, or as a **Rust crate** directly.

> The project was first called `savekit`, a name already used by a Godot save addon
> (`fernforestgames/godot-savekit`): see §11 for the systems that already exist.

---

## 1. Goals and boundaries

**It does:**

1. **Godot addon** installable in `addons/`, usable from GDScript, and **C# bindings** as a NuGet
   package, both with prebuilt binaries.
2. **Automatic progressive version**: the schema version is the number of the latest migration
   (`0001`, `0002`, …). Nobody writes it by hand.
3. **Change detection and migration generation**: at build time, from the command line or from a
   button in the Godot editor, the current schema is compared with the latest snapshot; if it
   changed, a migration file is generated with the old structure, the new structure and a function
   that copies the compatible fields. The developer completes the rest, or it takes the default.
4. **Protected destructive migrations**: a migration that loses data is marked `destructive` and
   is not applied without an explicit flag; a backup is always made before migrating.
5. **Format of choice**: compressed binary by default; JSON, RON, MessagePack, TOML for files a
   person can read.
6. **Verifiable integrity**: every file carries the schema hash, a checksum of the header and a
   digest (xxh3-64) of the final bytes (of the canonical text, for text formats). They are internal checks against corruption, so the
   fastest algorithm is used and it is not configurable.
7. **Optional encryption** of the payload; the header and the metadata always stay in clear
   (compressed text files are compressed as a whole, §5.2).

**It does not:**

- It is not a database: no queries, no partial saves per record.
- No backward (*down*) migrations: the per-version backups are enough.
- No cloud saves.
- Encryption, digest and checksums are not security against someone who decompiles the game: the
  key is in the game, and whoever recomputes digest and checksum can edit a save. They prevent
  casual editing, and are documented as such.

---

## 2. Who uses it and how

| User | What they install | Where they define the data | Where they write the migrations |
|---|---|---|---|
| **GDScript** | Addon from the Godot Asset Store or the release zip | Classes `extends SaveData` with typed `@export` | Generated `.gd` files |
| **C#** (Godot .NET, Unity, .NET) | `Upsave` NuGet package | Plain C# classes marked `[Saveable]` | Generated `.cs` files |
| **Rust** | `upsave` and `upsave-derive` from git or crates.io | Structs with `#[derive(Saveable)]` | Generated `.rs` files |

GDScript and C# users **do not install Rust**: the addon and the NuGet package contain the native
library already compiled for each platform. The GDScript migration generator runs inside the Godot
editor, the C# one is a `dotnet tool` (`dotnet upsave makemigrations`).

C# does not go through the GDExtension: a C# class cannot extend a GDScript or GDExtension class,
and calls through `GodotObject.Call` are untyped. The NuGet package calls `upsave-ffi`, a C ABI on
top of the core, through generated P/Invoke bindings and a thin typed C# API; the schema of the C#
classes is read by reflection.

---

## 3. Architecture

```
upsave/
├── Cargo.toml                    # workspace
├── crates/
│   ├── upsave/                   # pure Rust save engine and optional `upsave` CLI
│   │   └── src/core/            # container, formats, digests, encryption, migrations, backups
│   ├── upsave-derive/            # proc macros that reuse the schema in `upsave`
│   ├── upsave-godot/             # GDExtension (gdext): exposes the core to GDScript
│   └── upsave-ffi/               # C ABI of the core, used by the C# bindings
├── addons/upsave/                # Godot addon ready to copy into a project
│   ├── plugin.cfg
│   ├── upsave.gdextension
│   ├── bin/                      # prebuilt libraries (filled by the release CI)
│   └── editor/                   # GDScript EditorPlugin: panel, diff, .gd generator
├── bindings/csharp/              # Upsave NuGet package and `dotnet upsave` tool
├── examples/
│   ├── rust-basic/
│   ├── csharp-basic/
│   └── godot-demo/               # test Godot project (GDScript + C#)
├── tests/golden/                 # reference save files for each version of the format
└── docs/
    ├── format.md                 # byte-by-byte specification
    └── migrations.md             # guide: schema, snapshots, migrations, destructive flags
```

`SaveData`, `SaveMigration` and the other Godot classes are defined by the GDExtension, so GDScript
extends them directly.

**Hard rule:** only `upsave-godot` depends on `godot`. The migration engine, the formats and the
I/O live in `upsave` and are tested with `cargo test` without Godot.

---

## 4. Concepts

- **Schema**: the canonical description of the saved data (types, fields, order, nested types,
  enum variants). In Rust the derive produces it; in Godot the EditorPlugin produces it by reading
  the properties of the `SaveData` classes; in C# the bindings produce it by reflection. Besides
  the Rust primitives, it has the Godot value types a `SaveData` can export (`Vector2/3/4`,
  `Color`, `Rect2`, `Quaternion`, `StringName`, typed `Array` and `Dictionary`). The canonical
  form and the hash are computed only in `upsave`, so every front end gets the same hash.
- **Snapshot**: the frozen schema of a version, saved in `upsave/migrations/NNNN_name/schema.json`.
- **Schema hash**: BLAKE3 of the canonical form of the schema. It identifies the version without
  ambiguity.
- **Migration**: the step `N-1 → N`, with snapshot `N` and a conversion function.
- **Version**: the number of the latest migration. `0001_init` creates the initial schema.

Layout of the migrations in the game project:

```
upsave/migrations/
├── 0001_init/schema.json
├── 0002_add_inventory/{schema.json, migration.rs | migration.gd}
└── 0003_drop_legacy_stats/{schema.json, migration.rs | migration.gd}   # destructive = true
```

In Godot the EditorPlugin also writes an index of the migrations (`upsave/migrations/index.tres`)
that the game loads: an exported game may remap the file names, so listing the folders is not
reliable.

**Only data, never objects.** The schema accepts only data types: primitives, strings, the Godot
value types above, typed arrays and dictionaries, nested `SaveData`. A class that exports an
`Object`, `Resource`, `Node` or `Callable` stops the generation of the migration with an error, and
files are decoded only by the upsave codec, never by `bytes_to_var_with_objects` or `str_to_var`:
a tampered save shared online cannot create an object or run code.

Encryption key, format and compression are not part of the schema: the header says how each file
was written, so changing them needs no migration (§6.3).

---

## 5. File format (container v1)

### 5.1 Binary header (58 bytes, fixed, little-endian)

| Offset | Field | Type | Notes |
|---|---|---|---|
| 0 | `magic` | `[u8; 4]` | `b"UPSV"`: any tool recognizes an upsave file. Files of other games are rejected by `schema_hash` (or by `FutureSchema`, if their version is higher) |
| 4 | `container_version` | `u8` | Version of the upsave format, not of the game |
| 5 | `flags` | `u8` | bits 0-1 compression: 0 none · 1 LZ4 frame · 2 zstd · bit 2 encrypted payload |
| 6 | `format` | `u8` | 0 binary (`postcard`) · 1 JSON · 2 RON · 3 MessagePack · 4 TOML |
| 7 | `key_id` | `u8` | Which key of the game's key ring encrypted the payload; 0 if not encrypted |
| 8 | `schema_version` | `u16` | Number of the migration the file was written with |
| 10 | `meta_len` | `u32` | Length of the metadata; must not exceed the file size |
| 14 | `schema_hash` | `[u8; 16]` | BLAKE3 of the schema of version `schema_version`, truncated |
| 30 | `digest` / `nonce` | `[u8; 24]` | Not encrypted: xxh3-64 of `meta + payload`, zero-padded. Encrypted: the 24-byte nonce |
| 54 | `header_crc` | `u32` | CRC32 of bytes 0..54 |
| 58 | `meta` | `meta_len` bytes | Slot name, date, play time, free fields, optional screenshot. Always in clear |
| … | `payload` | rest of the file | Game state in the chosen format, compressed and/or encrypted |

**Order of the transformations when writing:** serialize → compress → encrypt → compute the digest
on the final bytes → write. **When reading:** verify `header_crc` → verify the digest, or decrypt,
which also verifies → decompress → deserialize → migrate. A corrupted file is rejected before
touching the decompressor or the deserializer.

When the payload is encrypted the digest is not needed: XChaCha20-Poly1305 already authenticates
the payload, and it authenticates the header (bytes 0..30) and the metadata too, passed as
associated data. So the same 24 bytes hold either the digest or the nonce.

**Checks:**

- `header_crc`: the header itself is intact, so a corrupted field gives `HeaderCorrupted` instead
  of a misleading error.
- `digest` or encryption: the metadata and the payload are intact (corruption, truncation, manual
  editing).
- `schema_hash`: the file was really written with the schema registered for its version. If a
  development build saved with a schema not yet migrated, the file is rejected with
  `SchemaMismatch` instead of being read with the wrong structure.

The metadata comes before the payload and is always in clear: the slot list reads only the start
of each file, without the key, without decompressing and without migrating, so old saves are listed
too. The metadata has its own fixed structure, not migrated. The guide says to put there only what
the load screen shows: it is readable by anyone.

**Updating only the metadata** (`save_meta`): a new file is written with the new header and
metadata and the same payload bytes, then renamed onto the old one. The payload is neither
decompressed nor deserialized. Not encrypted, the digest is recomputed; encrypted, the payload is
encrypted again with a new nonce, because the metadata is part of what the encryption
authenticates.

### 5.2 Text formats

With JSON, RON or TOML the **whole file is text**: the header becomes an `upsave` object at the top
of the document, with the same fields (hash and digest in hexadecimal), followed by `meta` and
`data`. The digest covers the canonical text of the document: for JSON and RON the text without
spacing, so that it does not depend on how numbers are parsed; for TOML compact JSON with sorted
keys. TOML has its own limits (no `null`, no array at
the root): the schema check reports them as an error if the schema cannot be represented.

By default a text file is compressed as a whole, in the standard frame format of the chosen
compressor, so its command-line tool opens it (`lz4 -d save.json.lz4`, `zstd -d save.json.zst`).
Without compression it is readable directly in an editor. A compressed text file has no metadata in
clear: the slot list decompresses it, which is acceptable for a mode chosen to read the files.

The loader recognizes the file from its first bytes: `UPSV` is the binary container; the LZ4 frame
(`04 22 4D 18`) or zstd (`28 B5 2F FD`) magic is a compressed text file, decompressed and then read
as text; anything else is read as text, with the format from the `upsave` object.

Encryption always uses the binary container of §5.1: an encrypted file is not readable anyway.

### 5.3 Default format

Binary `postcard`, compressed, compact and fast. The compression is chosen by the game:
`Compression::Fast` (LZ4, the default), `Compression::Small` (zstd, smaller and slower files) or
`Compression::None`. It works with migrations because each migration knows the exact structure of
the previous version (the snapshot): no self-describing format is needed.

In Rust the snapshot becomes a frozen struct, so serde decodes an old file. From Godot there is no
struct: `upsave` has a **schema-driven codec** that reads and writes the bytes of any version
from its `schema.json` alone, into a dynamic value that becomes a `Dictionary` (in C#, a dictionary
of `object`). The GDScript and C# migrations work on that value.

---

## 6. Migrations

### 6.1 Generation (`makemigrations`)

1. The current schema is computed and compared with the latest snapshot.
2. If the hash matches: nothing to do.
3. Otherwise `NNNN_<name>/` is generated with the new `schema.json` and the migration file:
   - fields with **the same name and a compatible type** are copied;
   - **new** fields get the default (`Default::default()` in Rust, the initial value declared in
     GDScript) with a `TODO` comment to review;
   - **removed** fields, **narrowed types** (e.g. `i64 → i32`) and **removed enum variants** mark
     the migration `destructive = true`;
   - **renames** cannot be guessed (a rename and "removed + added" are identical), so the
     generation is **interactive**: it lists everything removed and added and, for each removed
     field with an added field of compatible type, asks *"was `hp` renamed to `health`?"* (a prompt
     in the CLI and the `dotnet` tool, a dialog with checkboxes in the Godot editor). A confirmed
     rename is copied and is not destructive. In Rust, `#[upsave(renamed_from = "hp")]` declares it
     for the non-interactive CI.

Generated Rust example (`0002_add_inventory/migration.rs`):

```rust
// Generated by upsave. Review the TODOs before committing.
pub mod v1 { #[derive(upsave_derive::Frozen)] pub struct Player { pub name: String, pub hp: i32 } }
pub mod v2 { #[derive(upsave_derive::Frozen)] pub struct Player { pub name: String, pub hp: i32, pub inventory: Vec<u32> } }

pub const DESTRUCTIVE: bool = false;

pub fn migrate(old: v1::Player) -> v2::Player {
    v2::Player {
        name: old.name,
        hp: old.hp,
        inventory: Default::default(), // TODO: new field
    }
}
```

Generated GDScript example (`0002_add_inventory/migration.gd`):

```gdscript
# Generated by upsave. Review the TODOs before committing.
extends SaveMigration

const DESTRUCTIVE := false

func migrate(old: Dictionary) -> Dictionary:
	return {
		"name": old["name"],
		"hp": old["hp"],
		"inventory": [],  # TODO: new field
	}
```

In GDScript the migrations work on `Dictionary` (the language is dynamic); the core checks the
types by comparing the result with the snapshot of the target version.

### 6.2 Where the check runs

| Context | How |
|---|---|
| Rust, at build time | The derive compares the hash of the type with the snapshot (read with `include_str!`, so cargo recompiles when it changes) and emits a `compile_error!`: "schema changed, run `upsave makemigrations`" |
| Rust, full | `upsave makemigrations` runs a test generated by `upsave init` that prints the full schema, nested types included |
| Rust, new migrations | `upsave init` adds a `build.rs` with `rerun-if-changed` on `upsave/migrations/`: a proc-macro alone is not rerun when a new folder appears |
| C# | `dotnet upsave check` compares the classes with the snapshot and exits with an error if a migration is missing, in the build or in CI |
| Godot, editor | EditorPlugin panel with the diff and the "Generate migration" button; the `_build()` hook blocks the game from starting if the schema changed and was not migrated |
| Godot, CI | `godot --headless --script res://addons/upsave/cli.gd -- check` exits with an error if a migration is missing |

### 6.3 Loading

```text
load(path, options):
  verify magic, header_crc, container_version
  if encrypted: decrypt with the key of key_id (DecryptFailed if missing or wrong); else verify the digest
  if schema_version > latest known     → FutureSchema (file from a newer version of the game)
  if schema_hash ≠ snapshot[version]   → SchemaMismatch
  if the chain contains destructive migrations and !options.allow_destructive → DestructiveMigrationBlocked
  backup of the original file (name.v<version>.bak)
  apply the migrations in order
  optional: rewrite the file at the current version right away (options.rewrite)
```

`DestructiveMigrationBlocked` reports the list of destructive migrations involved and what they
lose, so the game can ask the player for confirmation before retrying with the flag.

Format, compression and encryption are read from the header, and the next save uses the current
settings. So turning encryption on or off, changing format or compression needs no migration. To
change the key, the game passes a key ring: the new key, used for writing, and the old ones, found
through `key_id`.

### 6.4 Bulk migration

`upsave migrate <folder> [--dry-run] [--allow-destructive]` brings all the saves of a folder to
the latest version, with backups and a final report (migrated, already up to date, failed). The
same function is exposed to Godot (`Upsave.migrate_folder()`).

---

## 7. API (draft)

### Rust

The `upsave-derive` package provides the macros. Install the CLI with
`cargo install upsave --features cli`.

```rust
use upsave_derive::Saveable;

#[derive(Saveable, Serialize, Deserialize)]
struct GameState { player: Player, seed: u64 }

let kit = Upsave::<GameState>::builder()
    .migrations(upsave_derive::include_migrations!("upsave/migrations"))
    .format(Format::Binary)         // default, compressed
    .compression(Compression::Fast) // default; Small, None
    .keys(KeyRing::new(2, key_v2).old(1, key_v1)) // optional
    .backups(3)
    .build()?;

kit.save(path, &state, &meta)?;                       // encode + atomic write
let bytes = kit.encode(&state, &meta)?;               // in memory only, also on a thread
kit.write_atomic(path, &bytes)?;
let loaded = kit.load(path, LoadOptions::default())?; // verify, migrate, decode
let meta = kit.read_meta(path)?;
kit.save_meta(path, &meta)?;                          // payload bytes left as they are
```

### GDScript

```gdscript
class_name PlayerData extends SaveData
@export var name: String
@export var hp: int = 100

var kit := Upsave.new()
kit.format = Upsave.FORMAT_BINARY
kit.save("user://saves/slot1.sav", data, {"slot_name": "Game 1"})
var result := kit.load("user://saves/slot1.sav", {"allow_destructive": false})
if result.error == Upsave.ERR_DESTRUCTIVE_MIGRATION_BLOCKED:
	# ask for confirmation, then reload with allow_destructive = true
	pass
```

### C#

```csharp
[Saveable]
public class PlayerData { public string Name = ""; public int Hp = 100; }

var kit = new Upsave<PlayerData>(new UpsaveOptions { Migrations = "upsave/migrations" });
kit.Save(path, data, new SaveMeta { SlotName = "Game 1" });
var result = kit.Load(path, new LoadOptions { AllowDestructive = false });
```

### Settings

A settings file apart from the saves (audio, video, controls): JSON, no compression, no
encryption, no backups. By default it is **tolerant** instead of migrated: unknown keys are
ignored, missing keys or keys of the wrong type take the default, so a changed setting at worst
goes back to its default. Migrations can be turned on, and then it behaves like a save with its
own migrations folder.

```gdscript
class_name GameSettings extends SaveData
@export var volume: float = 0.8

var settings := Settings.load("user://settings.json", GameSettings)  # never fails
Settings.save("user://settings.json", settings)
```

### Errors

`WrongMagic`, `HeaderCorrupted`, `UnsupportedContainer`, `DigestMismatch`, `SchemaMismatch`,
`FutureSchema`, `MissingMigration`, `DestructiveMigrationBlocked`, `DecryptFailed`, `Decode`, `Io`. In Godot they
become codes in `result.error` plus a readable message, in C# an `UpsaveException` with the code.

---

## 8. Decisions already made

- **Determinism:** for the same input `encode` produces the same bytes (sorted maps, no implicit
  timestamp in the payload). The golden tests need it, here and in the games.
- **Atomic write:** temporary file in the same folder, `sync_all`, `rename` onto the final file
  (`std::fs::rename` replaces on Windows too), `sync` of the folder on Unix.
- **Backups:** rotation `name.bak1…bakN` before every write, plus the per-version backup before
  every migration. `load_or_recover` tries the backups in order if the main file is corrupted.
- **Encryption:** XChaCha20-Poly1305 (RustCrypto), random nonce per write, header and metadata as
  associated data. The game provides a key ring; `key_id` says which key wrote the file.
- **Metadata:** variable length, always in clear, never migrated; `save_meta` rewrites it without
  touching the payload (§5.1).
- **Default:** binary compressed with LZ4. Text formats on request, compressed by default.
- **Cargo features:** `binary` (default), `json`, `ron`, `msgpack`, `toml`, `zstd`, `encrypt`.
  BLAKE3 (schema hash), xxh3 (digest) and LZ4 are always included. The Godot addon and the NuGet
  package are built with all of them.
- **Minimum Godot version:** 4.4, for the typed `Dictionary`.
- **Platforms:** Linux, Windows, macOS in v1; Android next, then Web (§12).
- **C# target:** `netstandard2.1` only: Unity, Godot .NET and .NET 8+ all load it.
- **Synchronous API in v1:** `save_async`/`load_async` on a real thread come later, next to the
  synchronous methods (§12). In GDScript, `await` without a thread would still freeze the game.
- **MSRV:** the stable Rust of the moment of F1, pinned in `.mise.toml` and in
  `rust-version`.
- **CI:** the workflows already in the repo, which call `Berack96/workflows`: `pr.yml` (tests +
  security), `title.yml`, `preview.yml` (tag `vYYYY.MM-preview.NNN` and pre-release on every push
  to `main`) and `release.yml` (promotion to `vX.Y.Z` by hand). They are to be extended with the
  build of `upsave-godot` and the publication of the crates (F11).
- **Multi-platform build:** only the addon and the NuGet package are built per platform; the
  crates go to crates.io as source. `preview.yml` builds `upsave-godot` and `upsave-ffi` in a
  matrix (Linux x86_64 `.so`, Windows x86_64
  `.dll`, macOS universal `.dylib` x86_64 + arm64), each with `test.yml` and an artifact. Only the
  release profile is built, also used by the editor instead of debug.
- **Addon distributed prebuilt:** the zip contains `addons/upsave/` with `bin/` and
  `upsave.gdextension`, which maps each platform to its library. Users do not install Rust; on
  export Godot includes only the library of the target platform. A third-party plugin that uses
  upsave asks to install the addon, without including a copy: two copies in the same project would
  register the same classes twice.
- **License:** MIT.
- **Version and publication:** in the repo `Cargo.toml` stays at `0.0.0`. `release.yml` computes
  the version from the PR titles. In `release.yml`, after the promotion, a `publish` job reads the
  tag from the output of `release.yml`, writes the version in the CI copy (`[workspace.package]
  version` and the internal `path` + `version` dependencies) and runs
  `cargo publish --workspace --allow-dirty`. The addon zip is built in `preview.yml` as
  `upsave-addon-<tag>.zip`, with the tag in `plugin.cfg` too, and the promotion reuses it without
  rebuilding: the compiled library does not contain the version, which is only in the zip name and
  in `plugin.cfg`. `release.yml` of Berack96/workflows (`v1.0.0`) renames the promoted zip by
  itself; a job repacks it before the promotion to write the final version in `plugin.cfg`.
- **Godot Asset Store:** the same release zip is uploaded by hand to store.godotengine.org at every
  release, until the store has an API to automate it. The legacy Asset Library is skipped: it
  downloads the repository archive, without the compiled libraries.

---

## 9. Phases

Difficulty from 1 to 5: ⭐ filled, ★ dark for the rest. Each phase closes only when its **Done
when** is verified.

### F1 · Workspace and CI setup · ⭐★★★★

Workspace with the six empty crates, `deny.toml`, Rust toolchain in
`.mise.toml` and real `lint`/`lint:check`/`test` tasks.

**Done when.** A PR runs fmt, clippy, tests and security, and a failure in any of them blocks it.

### F2 · Container v1 · ⭐⭐⭐★★

58-byte header with `header_crc`, metadata, binary format, LZ4 and zstd compression, xxh3
digest, `encode`, `load` without migrations, `read_meta`. Specification in
`docs/format.md`, golden files in `tests/golden/`.

**Done when.** Round-trip with the same value for every compression, an altered byte in the
payload gives `DigestMismatch` and in the header `HeaderCorrupted`, a `meta_len` larger than the
file gives an error without allocating, `read_meta` does not read the payload and the v1 golden
file still loads.

### F3 · Atomic write, backups and recovery · ⭐⭐★★★

`write_atomic`, backup rotation, `load_or_recover`, `save_meta`.

**Done when.** A write interrupted halfway leaves the previous file intact, with the main file
corrupted `load_or_recover` returns the most recent valid backup, and `save_meta` changes the
metadata leaving the payload bytes identical.

### F4 · Schema, hash and derive · ⭐⭐⭐⭐★

`#[derive(Saveable)]`: canonical description of the schema (structs, enums, primitives, `String`,
`Vec`, `Option`, sorted maps, the Godot value types of §4), BLAKE3 hash, `schema_hash` written and
verified on load, `renamed_from`, `compile_error!` when a type changes from the snapshot.

**Done when.** Changing a field of a test struct makes compilation fail with the `makemigrations`
message, and a file written with a schema different from the registered one gives
`SchemaMismatch`.

### F5 · Migration engine · ⭐⭐⭐⭐★

`N-1 → N` chain with frozen structs (`#[derive(Frozen)]`), validation of the chain at startup (no
gaps, no duplicates), `FutureSchema`, `MissingMigration`, `DESTRUCTIVE` flag, `allow_destructive`,
per-version backup, `rewrite`. The schema-driven codec of §5.3, with the chain also on dynamic
values, for Godot. In the Godot-first order the codec part comes first; the frozen structs follow
the derive of F4.

**Done when.** A v1 golden file loads as v3 through two migrations with the schema-driven codec;
once the derive exists, also with frozen structs, and the two give the same bytes once written
back; with a
destructive migration in the chain, loading without the flag gives `DestructiveMigrationBlocked`
and with the flag it succeeds, leaving the v1 backup.

### F6 · CLI and `makemigrations` for Rust · ⭐⭐⭐⭐★

`upsave init` (`upsave/migrations/` folder, schema dump test, `build.rs`), `makemigrations` (diff +
generation of the `.rs` with frozen structs and copy function), `migrate <folder> [--dry-run]
[--allow-destructive]`, `inspect <file>` (header and metadata), `verify <file>`.

**Done when.** On a test project, adding a field and removing another generates a migration that
compiles, marked destructive, and `migrate --dry-run` on a folder of v1 files reports what would
be migrated without touching them.

### F7 · Text formats and encryption · ⭐⭐★★★

JSON, RON, MessagePack, TOML with the text header of §5.2, compressed or not; XChaCha20-Poly1305
encryption of the payload with key ring and `key_id`.

**Done when.** The same state round-trips in all formats, a file encrypted with the wrong key gives
`DecryptFailed`, a file written with an old key loads and is saved again with the new one, an
altered metadata byte in an encrypted file is rejected, `save_meta` on an encrypted file keeps it
loadable, and an uncompressed JSON file stays
readable in a text editor.

### F8 · GDExtension `upsave-godot` · ⭐⭐⭐★★

`Upsave`, `SaveData`, `SaveMigration`, `SaveSlots` classes exposed to GDScript; conversion
between `SaveData`/`Dictionary` and the schema; migration chain with GDScript steps (`Callable`);
slot list with metadata and screenshots without loading the payloads; migrations loaded from
`index.tres`; `Autosave` node (interval, scene change, quit, app paused on mobile); `Settings`
(§7).

**Done when.** The `examples/godot-demo` project saves, autosaves, lists the slots in its example
slot menu and reloads migrating from a previous version using only GDScript, and its settings
survive a changed type by falling back to the default.

### F9 · EditorPlugin: diff and GDScript generator · ⭐⭐⭐⭐★

Editor panel with the state of the schema, readable diff, "Generate migration" button that writes
`NNNN_name/{schema.json, migration.gd}` and updates `index.tres`, rename dialog (§6.1), `_build()`
hook that blocks the start if a migration is missing, `cli.gd` for headless CI.

**Done when.** Adding an `@export` to a `SaveData` class shows the diff in the panel, the button
generates a migration that the game applies on the next load, the same works in an exported build,
and `cli.gd -- check` fails in CI until the migration exists.

### F10 · C# bindings (NuGet) · ⭐⭐⭐⭐★

`upsave-ffi` (C ABI of the core), generated P/Invoke bindings and typed C# API, schema of the
`[Saveable]` classes by reflection, migrations in `.cs` on the dynamic value, `dotnet upsave`
tool (`makemigrations`, `check`), NuGet package with the native libraries in
`runtimes/<rid>/native/`.

**Done when.** `examples/csharp-basic` (plain .NET) and the C# part of `examples/godot-demo`
install the package, save, load and migrate with a generated `.cs` migration, without writing
Rust.

### F11 · Package and release · ⭐⭐⭐★★

Multi-platform release of the binaries, addon zip, NuGet package, README with a quick start for
Rust, GDScript and C#, `docs/migrations.md`, tag `v0.1.0`, publication on crates.io and nuget.org
from the `publish` job of `release.yml` (§8), zip uploaded to the Godot Asset Store.

**Done when.** A new Godot project installs the release zip and saves and loads on Linux,
Windows and macOS without a Rust toolchain installed.

**Parallelizable:** after F1, F2 and F4 proceed in parallel; F3 and F7 after F2; F5 needs F2 and
F4; F6 after F5; F8 and F10 after F5; F9 after F8; F11 closes.

**Order: Godot first.** Most users come from Godot, so the first usable release is the GDScript
path: F1, F2, F3, the schema and hash of F4 without the derive, F5 with the schema-driven codec, F8,
F9, then a first F11 for Linux, Windows and macOS. The derive of F4, F6 (Rust), F7 and F10 (C#)
come after.

---

## 10. Risks

| Risk | Mitigation |
|---|---|
| The derive sees only the tokens of its own struct, not the nested types | Per-type check at build time, full check in the dump test and in `makemigrations` |
| Codegen of frozen structs with nested types, generics, types from other crates | v1 limited to structs, enums, primitives, `String`, `Vec`, `Option`, maps; the rest gives a clear error |
| Untyped `Dictionary` and `Array` in GDScript cannot be introspected | The outer type is tracked; the guide recommends typed arrays and nested `SaveData` classes |
| Compatibility between versions of Godot and gdext | Minimum Godot version declared (4.4) and CI that imports the demo project |
| Platforms without threads or with limited GDExtension (Web, mobile) | Out of v1 (§12). Many Godot games, game jams on itch.io above all, are exported for the browser: the README says it clearly at the top |
| The schema-driven codec and the frozen structs read the same bytes in two different ways | One codec in `upsave`, and golden tests that decode every golden file both ways (F5) |
| Unsigned macOS libraries can be blocked by Gatekeeper when the addon is downloaded | Check in F11 on a clean Mac; if blocked, sign and notarize in the release CI, or document how to unblock |
| Unity with IL2CPP, and iOS, need the native library linked statically | Out of the first NuGet release (§12); the C ABI of `upsave-ffi` already allows it |
| Exported Godot games may not include `schema.json` files, or remap file names | `index.tres` generated by the EditorPlugin, and the F9 check on an exported build |

---

## 11. Existing systems

Checked on 2026-11-05. Most features come from the authors' own pages: none of these was tried.

### Godot

| Addon | Price | What it has |
|---|---|---|
| **SaveGuard** | Paid ($2.99) | Named slots with metadata, versioned saves with migration callbacks, SHA-256 check with fallback to the previous save, temp file + rename, binary or JSON, optional encryption, autosave, ready-made slot menu UI |
| **SaveForge** (SaturnKM) | Paid | Visual editor dock, AES-256 encryption, SHA-256 integrity check, atomic writes, rolling backups |
| **EasyStore** | Free, MIT | Migrations registered by hand (`from → to` callables) and applied on load; slots, autosave, async I/O |
| **SaveState** | Free, paid Pro | Atomic writes, `.bak` backups, schema migrations, `Saveable` node groups; Pro adds encryption and async |
| **Godot Save/Load System** (CindieForge) | Paid | Migrations between format versions, by rules or callables |
| **RescueSlot** | Free Lite, paid Pro | Versioned JSON; rotating backups, corruption recovery and sequential migrations only in Pro |
| **SaveKit** (fernforestgames) | Free, MIT | Saveable node group, reflection of the exported properties that differ from their defaults, re-instancing of missing nodes from their scene, resources loaded only from `res://`, JSON and binary; no migrations |
| **Save Engine** | Free, MIT, beta | Slots and autosave |
| **Enhanced Save System** | – | Autosave, screenshots, encryption |
| **Save Made Easy** | Free, MIT | Nested variables, Resources, encryption |
| **SaveFlow Lite** | Free, MIT | Save/load owned by each scene |

### Rust

| Crate | What it has |
|---|---|
| **version-migrate** | One struct per version and explicit migrations, with a check of the migration paths; any serde format |
| **bevy_save** | Reflection-based migrations for Bevy, with a version per type |
| **savefile** | Versioned binary serialization with a schema check on load |

### What upsave adds

In all of them the developer writes each migration by hand, and the library only runs the chain in
order. None of them:

- detects by itself that the data changed, comparing the schema with the latest snapshot, and
  generates the migration to complete (`makemigrations`, §6.1);
- marks the migrations that lose data and refuses them without an explicit flag;
- blocks the game in the editor, and the CI, while a migration is missing (§6.2);
- checks that a file was written with the schema registered for its version (`schema_hash`);
- has one core for GDScript, C# and Rust, without Rust for Godot and C# users.

Already in this plan, as in the others: slots with metadata and screenshot, digest with fallback to
a backup, atomic writes, backups, binary and text formats, encryption.

Also in this plan, found in the others: an autosave node, an example slot menu, a settings file
apart from the saves. After v1 (§12): automatic saving of the nodes of a scene, save and load
without freezing the game, an editor dock to inspect save files.

Sources: [SaveGuard](https://forum.godotengine.org/t/saveguard-save-slots-migrations-and-corruption-recovery-for-godot-4/145403),
[SaveForge](https://saturnkm.itch.io/saveforge), [EasyStore](https://github.com/IUXGames/EasyStore),
[SaveState](https://awesome.ecosyste.ms/projects/github.com%2Fyoussof20%2Fsavestate),
[Godot Save/Load System](https://cindieforge.itch.io/godot-saveload-system),
[RescueSlot](https://shell-code.itch.io/rescueslot-lite),
[SaveKit](https://store.godotengine.org/asset/fernforestgames/savekit/),
[Save Engine](https://godotengine.org/asset-library/asset/15102),
[Enhanced Save System](https://store.godotengine.org/asset/amiya-desi/enahnce-save-system/),
[SaveFlow Lite](https://forum.godotengine.org/t/saveflow-lite-1-0-3-scene-owned-save-load-workflow-plugin-for-godot-4-6/138613),
[version-migrate](https://github.com/ynishi/version-migrate), [bevy_save](https://github.com/hankjordan/bevy_save),
[savefile](https://github.com/avl/savefile).

---

## 12. After v1

| Item | What |
|---|---|
| **Async** | `save_async`/`load_async` on a thread, with a signal at the end, so big saves do not freeze the game |
| **Nodes** | Automatic saving of the nodes of a scene (saveable group, exported properties, re-instancing of missing nodes) on top of `SaveData` |
| **Inspector** | Editor dock to open a save file and see header, metadata and data; until then `cli.gd -- inspect` |
| **Slot menu in the addon** | The example slot menu of the demo as a ready scene, if people ask for it |
| **Platforms** | Android, then Web (gdext on Web is experimental), then iOS and Unity IL2CPP with a statically linked library |
| **Asset Store upload** | Automated from `release.yml` once the store has an API |
