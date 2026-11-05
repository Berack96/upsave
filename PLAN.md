# upsave — Development plan

Save system for games with **versioned migrations like a database migrator**, but without a
database: every save file carries the version of its schema, and on load it is brought to the
latest version by applying the generated migrations in order.

It is used as a **Godot addon from GDScript or C#**, without writing Rust, or as a **Rust crate**
directly.

> The project was first called `savekit`, a name already used by a Godot save addon
> (`fernforestgames/godot-savekit`): see §11 for the systems that already exist.

---

## 1. Goals and boundaries

**It does:**

1. **Godot addon** installable in `addons/`, usable from GDScript and C#, with prebuilt binaries.
2. **Automatic progressive version**: the schema version is the number of the latest migration
   (`0001`, `0002`, …). Nobody writes it by hand.
3. **Change detection and migration generation**: at build time, from the command line or from a
   button in the Godot editor, the current schema is compared with the latest snapshot; if it
   changed, a migration file is generated with the old structure, the new structure and a function
   that copies the compatible fields. The developer completes the rest, or it takes the default.
4. **Protected destructive migrations**: a migration that loses data is marked `destructive` and
   is not applied without an explicit flag; a backup is always made before migrating.
5. **Format of choice**: binary by default, JSON, RON, MessagePack, TOML.
6. **Verifiable integrity**: every file carries the schema hash and a configurable digest
   (SHA-256 by default) of the final bytes.
7. **Optional encryption** of the payload.

**It does not:**

- It is not a database: no queries, no partial saves per record.
- No backward (*down*) migrations in v1 (see Q-DOWN).
- No cloud saves.
- Encryption is not security against someone who decompiles the game: the key is in the game. It
  prevents casual editing of the saves, and is documented as such.

---

## 2. Who uses it and how

| User | What they install | Where they define the data | Where they write the migrations |
|---|---|---|---|
| **GDScript** | Addon from the Asset Library or the release zip | Classes `extends SaveData` with typed `@export` | Generated `.gd` files |
| **C# (Godot .NET)** | Same addon, plus the included `Upsave.cs` wrapper | Classes `[GlobalClass] partial class … : SaveData` with `[Export]` | `.gd` files (v1), `.cs` (phase F10) |
| **Rust** | Crate from git or crates.io | Structs with `#[derive(Saveable)]` | Generated `.rs` files |

GDScript and C# users **do not install Rust**: the addon contains the GDExtension library already
compiled for each platform, and the migration generator runs inside the Godot editor.

C# reaches the GDExtension classes through the Godot API (`ClassDB`, `GodotObject.Call`), which is
not typed: that is why the addon includes a hand-written C# wrapper with typed methods.

---

## 3. Architecture

```
upsave/
├── Cargo.toml                    # workspace
├── crates/
│   ├── upsave-core/              # pure Rust: container, formats, digests, encryption,
│   │                             #   migration engine, backups. Zero engine dependencies
│   ├── upsave-derive/            # proc-macro #[derive(Saveable)]
│   ├── upsave/                   # Rust facade: core + derive, the crate Rust games use
│   ├── upsave-cli/               # `upsave makemigrations | migrate | inspect | verify`
│   └── upsave-godot/             # GDExtension (gdext): exposes the core to GDScript and C#
├── addons/upsave/                # Godot addon ready to copy into a project
│   ├── plugin.cfg
│   ├── upsave.gdextension
│   ├── bin/                      # prebuilt libraries (filled by the release CI)
│   ├── editor/                   # GDScript EditorPlugin: panel, diff, .gd generator
│   ├── save_data.gd              # SaveData base class
│   └── csharp/Upsave.cs          # typed wrapper for Godot .NET
├── examples/
│   ├── rust-basic/
│   └── godot-demo/               # test Godot project (GDScript + C#)
├── tests/golden/                 # reference save files for each version of the format
└── docs/
    ├── format.md                 # byte-by-byte specification
    └── migrations.md             # guide: schema, snapshots, migrations, destructive flags
```

**Hard rule:** only `upsave-godot` depends on `godot`. The migration engine, the formats and the
I/O live in `upsave-core` and are tested with `cargo test` without Godot.

---

## 4. Concepts

- **Schema**: the canonical description of the saved data (types, fields, order, nested types,
  enum variants). In Rust the derive produces it; in Godot the EditorPlugin produces it by reading
  the properties of the `SaveData` classes.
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

---

## 5. File format (container v1)

### 5.1 Binary header (96 bytes, little-endian)

| Offset | Field | Type | Notes |
|---|---|---|---|
| 0 | `magic` | `[u8; 8]` | Chosen by the game, e.g. `b"MYGAME!!"`: rejects the files of other games |
| 8 | `container_version` | `u16` | Version of the upsave format, not of the game |
| 10 | `flags` | `u16` | bit 0 LZ4 compression · bit 1 encrypted payload · bit 2 encrypted metadata |
| 12 | `format` | `u8` | 0 binary (`postcard`) · 1 JSON · 2 RON · 3 MessagePack · 4 TOML |
| 13 | `digest_algo` | `u8` | 0 none · 1 CRC32 · 2 xxh3-64 · 3 SHA-256 (default) · 4 BLAKE3 |
| 14 | `reserved` | `u16` | Zero |
| 16 | `schema_version` | `u32` | Number of the migration the file was written with |
| 20 | `meta_len` | `u32` | Length of the metadata section on disk |
| 24 | `payload_len` | `u64` | Length of the payload on disk |
| 32 | `schema_hash` | `[u8; 32]` | BLAKE3 of the schema of version `schema_version` |
| 64 | `digest` | `[u8; 32]` | Digest of `meta + payload` as they are on disk; shorter algorithms are zero-padded |
| 96 | `nonce` | `[u8; 24]` | Only if encrypted (XChaCha20-Poly1305) |
| … | `meta` | `meta_len` bytes | Slot name, date, play time, free fields, optional screenshot |
| … | `payload` | `payload_len` bytes | Game state in the chosen format, compressed and/or encrypted |

**Order of the transformations when writing:** serialize → compress → encrypt → compute the digest
on the final bytes → write. **When reading:** verify the digest → decrypt → decompress →
deserialize → migrate. A corrupted file is rejected before touching the encryption or the
deserializer.

**Double check:**

- `digest`: the bytes on disk are intact (corruption, truncation, manual editing).
- `schema_hash`: the file was really written with the schema registered for its version. If a
  development build saved with a schema not yet migrated, the file is rejected with
  `SchemaMismatch` instead of being read with the wrong structure.

The metadata comes before the payload and is read without decompressing it: the slot list loads no
game. It is in clear text by default (the load screen needs it) and can be encrypted with bit 2.

### 5.2 Text formats

With JSON, RON or TOML the file stays readable: the header becomes an `upsave` object at the top of
the document, with the same fields (hash and digest in hexadecimal), followed by `meta` and `data`.
The digest covers the canonical text of `meta` + `data`. TOML has its own limits (no `null`, no
array at the root): the derive reports them as an error if the schema cannot be represented.

### 5.3 Default format

Binary `postcard`, compact and fast. It works with migrations because each migration knows the
exact structure of the previous version (the snapshot): no self-describing format is needed.

In Rust the snapshot becomes a frozen struct, so serde decodes an old file. From Godot there is no
struct: `upsave-core` has a **schema-driven codec** that reads and writes the bytes of any version
from its `schema.json` alone, into a dynamic value that becomes a `Dictionary`. The GDScript and C#
migrations work on that value.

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
   - **renames** cannot be guessed (a rename and "removed + added" are identical): they are
     declared with `#[upsave(renamed_from = "hp")]` in Rust or `@export_custom`/an equivalent
     annotation in GDScript (see Q-GD-RENAME). Without a declaration they become removal +
     addition, hence destructive.

Generated Rust example (`0002_add_inventory/migration.rs`):

```rust
// Generated by upsave. Review the TODOs before committing.
pub mod v1 { #[derive(upsave::Frozen)] pub struct Player { pub name: String, pub hp: i32 } }
pub mod v2 { #[derive(upsave::Frozen)] pub struct Player { pub name: String, pub hp: i32, pub inventory: Vec<u32> } }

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
| Godot, editor | EditorPlugin panel with the diff and the "Generate migration" button; the `_build()` hook blocks the game from starting if the schema changed and was not migrated |
| Godot, CI | `godot --headless --script res://addons/upsave/cli.gd -- check` exits with an error if a migration is missing |

### 6.3 Loading

```text
load(path, options):
  verify magic, container_version, digest
  if schema_version > latest known     → FutureSchema (file from a newer version of the game)
  if schema_hash ≠ snapshot[version]   → SchemaMismatch
  if the chain contains destructive migrations and !options.allow_destructive → DestructiveMigrationBlocked
  backup of the original file (name.v<version>.bak)
  apply the migrations in order
  optional: rewrite the file at the current version right away (options.rewrite)
```

`DestructiveMigrationBlocked` reports the list of destructive migrations involved and what they
lose, so the game can ask the player for confirmation before retrying with the flag.

### 6.4 Bulk migration

`upsave migrate <folder> [--dry-run] [--allow-destructive]` brings all the saves of a folder to
the latest version, with backups and a final report (migrated, already up to date, failed). The
same function is exposed to Godot (`Upsave.migrate_folder()`).

---

## 7. API (draft)

### Rust

```rust
#[derive(Saveable, Serialize, Deserialize)]
struct GameState { player: Player, seed: u64 }

let kit = Upsave::<GameState>::builder()
    .magic(*b"MYGAME!!")
    .migrations(upsave::include_migrations!("upsave/migrations"))
    .format(Format::Binary)
    .digest(Digest::Sha256)
    .encryption(Some(key))          // optional
    .backups(3)
    .build()?;

kit.save(path, &state, &meta)?;                       // encode + atomic write
let bytes = kit.encode(&state, &meta)?;               // in memory only, also on a thread
kit.write_atomic(path, &bytes)?;
let loaded = kit.load(path, LoadOptions::default())?; // verify, migrate, decode
let meta = kit.read_meta(path)?;
```

### GDScript

```gdscript
class_name PlayerData extends SaveData
@export var name: String
@export var hp: int = 100

var kit := Upsave.new()
kit.magic = "MYGAME!!"
kit.format = Upsave.FORMAT_BINARY
kit.save("user://saves/slot1.sav", data, {"slot_name": "Game 1"})
var result := kit.load("user://saves/slot1.sav", {"allow_destructive": false})
if result.error == Upsave.ERR_DESTRUCTIVE_MIGRATION_BLOCKED:
	# ask for confirmation, then reload with allow_destructive = true
	pass
```

### Errors

`WrongMagic`, `UnsupportedContainer`, `DigestMismatch`, `SchemaMismatch`, `FutureSchema`,
`MissingMigration`, `DestructiveMigrationBlocked`, `DecryptFailed`, `Decode`, `Io`. In Godot they
become codes in `result.error` plus a readable message.

---

## 8. Decisions already made

- **Determinism:** for the same input `encode` produces the same bytes (sorted maps, no implicit
  timestamp in the payload). The golden tests need it, here and in the games.
- **Atomic write:** temporary file in the same folder, `sync_all`, `rename` onto the final file
  (`std::fs::rename` replaces on Windows too), `sync` of the folder on Unix.
- **Backups:** rotation `name.bak1…bakN` before every write, plus the per-version backup before
  every migration. `load_or_recover` tries the backups in order if the main file is corrupted.
- **Encryption:** XChaCha20-Poly1305 (RustCrypto), random nonce per file. The game provides the
  key.
- **Cargo features:** `binary` (default), `json`, `ron`, `msgpack`, `toml`, `lz4`, `encrypt`,
  `sha2`, `blake3`. The Godot addon is built with all of them.
- **CI:** the workflows already in the repo, which call `Berack96/workflows`: `pr.yml` (tests +
  security), `title.yml`, `preview.yml` (tag `vYYYY.MM-preview.NNN` and pre-release on every push
  to `main`) and `release.yml` (promotion to `vX.Y.Z` by hand). They are to be extended with the
  build of `upsave-godot` and the publication of the crates (F11).
- **Multi-platform build:** only the addon is built per platform; the crates go to crates.io as
  source. `preview.yml` builds `upsave-godot` in a matrix (Linux x86_64 `.so`, Windows x86_64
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
  in `plugin.cfg` (see Q-ZIPVER).

---

## 9. Phases

Difficulty from 1 to 5: ⭐ filled, ★ dark for the rest. Each phase closes only when its **Done
when** is verified.

### F1 · Workspace and CI setup · ⭐★★★★

Workspace with the five empty crates, `rust-toolchain.toml`, `deny.toml`, Rust toolchain in
`.mise.toml` and real `lint`/`lint:check`/`test` tasks.

**Done when.** A PR runs fmt, clippy, tests and security, and a failure in any of them blocks it.

### F2 · Container v1 · ⭐⭐⭐★★

96-byte header, metadata, binary format, LZ4, configurable digest (CRC32, xxh3, SHA-256, BLAKE3),
`encode`, `load` without migrations, `read_meta`. Specification in `docs/format.md`, golden files
in `tests/golden/`.

**Done when.** Round-trip with the same value for every digest algorithm, an altered byte gives
`DigestMismatch`, `read_meta` does not read the payload and the v1 golden file still loads.

### F3 · Atomic write, backups and recovery · ⭐⭐★★★

`write_atomic`, backup rotation, `load_or_recover`.

**Done when.** A write interrupted halfway leaves the previous file intact, and with the main file
corrupted `load_or_recover` returns the most recent valid backup.

### F4 · Schema, hash and derive · ⭐⭐⭐⭐★

`#[derive(Saveable)]`: canonical description of the schema (structs, enums, primitives, `String`,
`Vec`, `Option`, sorted maps), BLAKE3 hash, `schema_hash` written and verified on load,
`renamed_from`, `compile_error!` when a type changes from the snapshot.

**Done when.** Changing a field of a test struct makes compilation fail with the `makemigrations`
message, and a file written with a schema different from the registered one gives
`SchemaMismatch`.

### F5 · Migration engine · ⭐⭐⭐⭐★

`N-1 → N` chain with frozen structs (`#[derive(Frozen)]`), validation of the chain at startup (no
gaps, no duplicates), `FutureSchema`, `MissingMigration`, `DESTRUCTIVE` flag, `allow_destructive`,
per-version backup, `rewrite`. The schema-driven codec of §5.3, with the chain also on dynamic
values, for Godot.

**Done when.** A v1 golden file loads as v3 through two migrations, both with frozen structs and
with the schema-driven codec alone, and the two give the same bytes once written back; with a
destructive migration in the chain, loading without the flag gives `DestructiveMigrationBlocked`
and with the flag it succeeds, leaving the v1 backup.

### F6 · CLI and `makemigrations` for Rust · ⭐⭐⭐⭐★

`upsave init` (`upsave/migrations/` folder, schema dump test), `makemigrations` (diff +
generation of the `.rs` with frozen structs and copy function), `migrate <folder> [--dry-run]
[--allow-destructive]`, `inspect <file>` (header and metadata), `verify <file>`.

**Done when.** On a test project, adding a field and removing another generates a migration that
compiles, marked destructive, and `migrate --dry-run` on a folder of v1 files reports what would
be migrated without touching them.

### F7 · Text formats and encryption · ⭐⭐★★★

JSON, RON, MessagePack, TOML with the text header of §5.2; XChaCha20-Poly1305 encryption of the
payload and optionally the metadata.

**Done when.** The same state round-trips in all formats, a file encrypted with the wrong key gives
`DecryptFailed`, and a JSON file stays readable in a text editor.

### F8 · GDExtension `upsave-godot` · ⭐⭐⭐★★

`Upsave`, `SaveData`, `SaveMigration`, `SaveSlots` classes exposed to GDScript; conversion
between `SaveData`/`Dictionary` and the schema; migration chain with GDScript steps (`Callable`);
slot list with metadata and screenshots without loading the payloads.

**Done when.** The `examples/godot-demo` project saves, lists the slots and reloads migrating from
a previous version using only GDScript.

### F9 · EditorPlugin: diff and GDScript generator · ⭐⭐⭐⭐★

Editor panel with the state of the schema, readable diff, "Generate migration" button that writes
`NNNN_name/{schema.json, migration.gd}`, `_build()` hook that blocks the start if a migration is
missing, `cli.gd` for headless CI.

**Done when.** Adding an `@export` to a `SaveData` class shows the diff in the panel, the button
generates a migration that the game applies on the next load, and `cli.gd -- check` fails in CI
until the migration exists.

### F10 · C# support · ⭐⭐⭐★★

Typed `Upsave.cs` wrapper, C# `SaveData` classes recognized by the EditorPlugin (the `[Export]`
properties show up in `get_property_list`), and generation of the migrations in `.cs` as an
alternative to `.gd`.

**Done when.** The C# part of `examples/godot-demo` saves, loads and migrates with a generated
`.cs` migration, without writing Rust.

### F11 · Package and release · ⭐⭐⭐★★

Multi-platform release of the binaries, addon zip, README with a quick start for Rust, GDScript
and C#, `docs/migrations.md`, tag `v0.1.0`, publication on crates.io from the `publish` job of
`release.yml` (§8), possibly the Godot Asset Library.

**Done when.** A new Godot project installs the release zip and saves and loads on Linux and
Windows without a Rust toolchain installed.

**Parallelizable:** after F1, F2 and F4 proceed in parallel; F3 and F7 after F2; F5 needs F2 and
F4; F6 after F5; F8 after F5; F9 and F10 after F8; F11 closes.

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
| Compatibility between versions of Godot and gdext | Minimum Godot version declared (Q-GODOT) and CI that imports the demo project |
| Platforms without threads or with limited GDExtension (Web, mobile) | Out of v1 (Q-PLATFORMS). Many Godot games, game jams on itch.io above all, are exported for the browser: the README says it clearly at the top |
| The schema-driven codec and the frozen structs read the same bytes in two different ways | One codec in `upsave-core`, and golden tests that decode every golden file both ways (F5) |
| Unsigned macOS libraries can be blocked by Gatekeeper when the addon is downloaded | Check in F11 on a clean Mac; if blocked, sign and notarize in the release CI, or document how to unblock |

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
- has one core for GDScript, C# and Rust, without Rust for Godot users.

Already in this plan, as in the others: slots with metadata and screenshot, digest with fallback to
a backup, atomic writes, backups, binary and text formats, encryption.

Not in this plan yet, found in the others: autosave (Q-AUTOSAVE), a ready-made slot menu
(Q-SLOT-UI), automatic saving of the nodes of a scene (Q-NODES), save and load without freezing the
game from GDScript (Q-ASYNC), a settings file apart from the saves (Q-SETTINGS), an editor dock to
inspect save files (Q-INSPECTOR), no Resources or objects created from a save file (Q-RESOURCES).

Sources: [SaveGuard](https://forum.godotengine.org/t/saveguard-save-slots-migrations-and-corruption-recovery-for-godot-4/145403),
[SaveForge](https://saturnkm.itch.io/saveforge), [EasyStore](https://github.com/IUXGames/EasyStore),
[SaveState](https://awesome.ecosyste.ms/projects/github.com%2Fyoussof20%2Fsavestate),
[Godot Save/Load System](https://cindieforge.itch.io/godot-saveload-system),
[RescueSlot](https://shell-code.itch.io/rescueslot-lite),
[SaveKit](https://store.godotengine.org/asset/fernforestgames/savekit/),
[Save Engine](https://godotengine.org/asset-library/asset/edit/15102),
[Enhanced Save System](https://store.godotengine.org/asset/amiya-desi/enahnce-save-system/),
[SaveFlow Lite](https://forum.godotengine.org/t/saveflow-lite-1-0-3-scene-owned-save-load-workflow-plugin-for-godot-4-6/138613),
[version-migrate](https://github.com/ynishi/version-migrate), [bevy_save](https://github.com/hankjordan/bevy_save),
[savefile](https://github.com/avl/savefile).

---

## 12. Open questions

| ID | Question | Needed by |
|----|----------|-----------|
| **Q-MSRV** | Minimum supported Rust version | F1 |
| **Q-GODOT** | Minimum Godot version (4.3+ for stable gdext?) | F8 |
| **Q-DIGEST** | SHA-256 default (proposed) or BLAKE3 (faster, less known) | F2 |
| **Q-GD-RENAME** | How a rename is declared in GDScript (annotation, comment, metadata in the snapshot) | F9 |
| **Q-DOWN** | Are backward migrations needed? Proposal: no, the per-version backups are enough | F5 |
| **Q-CS-MIG** | Are C# migrations needed, or are the `.gd` ones enough for C# projects too? | F10 |
| **Q-PLATFORMS** | Which platforms besides Linux, Windows, macOS (Android, iOS, Web) | F11 |
| **Q-ZIPVER** | On promotion the zip must become `upsave-addon-vX.Y.Z.zip` with the same version in `plugin.cfg`, without rebuilding. `release.yml` of Berack96/workflows (`v1.0.0`) renames the promoted files and accepts `artifact` with `from` too: the zip name comes by itself, `plugin.cfg` needs a job that repacks the zip before the promotion | F11 |
| **Q-PUBLISH** | Publish on the Godot Asset Library too, or only in the GitHub releases | F11 |
| **Q-AUTOSAVE** | Autosave built in (interval, on scene change, on quit) or left to the game | F8 |
| **Q-SLOT-UI** | A ready-made slot menu (list, save, load, delete) for who does not want to build one | F9 |
| **Q-NODES** | Automatic saving of the nodes of a scene (a saveable group, exported properties, re-instancing of missing nodes) on top of `SaveData`: the easiest path for who programs little | F8 |
| **Q-ASYNC** | Save and load from GDScript on a thread, with a signal at the end, so the game does not freeze | F8 |
| **Q-SETTINGS** | A settings file apart from the saves (audio, video, controls), with the same migrations | F8 |
| **Q-INSPECTOR** | An editor dock to open a save file and see header, metadata and data, like `upsave inspect` | F9 |
| **Q-RESOURCES** | No Godot Resources or objects created from a save file, only the data of the schema: a save shared online must not run code | F8 |
