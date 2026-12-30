# upsave

[![crates.io](https://img.shields.io/crates/v/upsave.svg)](https://crates.io/crates/upsave)
[![docs.rs](https://docs.rs/upsave/badge.svg)](https://docs.rs/upsave)
[![CI](https://github.com/Berack96/upsave/actions/workflows/pr.yml/badge.svg)](https://github.com/Berack96/upsave/actions/workflows/pr.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Save system for games with versioned schema migrations, atomic writes, backup rotation, integrity checks, and optional encryption.

## Features

- **Automatic schema versioning**: each save file carries its schema version and BLAKE3 schema hash; `#[derive(Saveable)]` checks your types against the latest snapshot at compile time.
- **Generated migrations**: `upsave makemigrations` diffs the current schema against the latest snapshot and generates a Rust migration module on frozen types.
- **Protected destructive migrations**: migrations that drop or narrow data are marked `DESTRUCTIVE = true` and require `allow_destructive` to run; per-version backups are kept before migrating.
- **Multiple formats & compression**: compact binary (postcard + LZ4 by default, optional zstd) or human-readable JSON, RON, MessagePack, and TOML.
- **Integrity & recovery**: header CRC32, xxh3-64 payload digest, atomic writes, and automatic fallback to the latest valid backup (`load_or_recover`).
- **Optional encryption**: XChaCha20-Poly1305 payload encryption with key rotation (`KeyRing`), keeping headers and metadata readable.
- **Godot addon**: GDExtension and EditorPlugin for GDScript games (`addons/upsave/`).

## Installation

Add the library and macros to your game and install the CLI tool:

```bash
cargo add upsave upsave-derive
cargo add serde --features derive
cargo install upsave --features cli
```

## Quick Start

1. Derive `Saveable` on your save state:

```rust
use serde::{Deserialize, Serialize};
use upsave_derive::Saveable;

#[derive(Saveable, Serialize, Deserialize)]
pub struct GameState {
    pub player: String,
    pub level: u32,
}
```

2. Initialize the migrations folder and create the initial snapshot:

```bash
upsave init my_game::GameState
upsave makemigrations
```

3. Save and load with automatic migration:

```rust
let migrations = upsave_derive::include_migrations!("upsave/migrations")?;
let state = GameState {
    player: "Ada".into(),
    level: 3,
};
let meta = upsave::Meta {
    slot_name: "Slot 1".into(),
    ..Default::default()
};

let bytes = upsave::encode_saveable(&state, &meta, upsave::Compression::Fast, &migrations)?;
upsave::write_with_backups("slot1.sav", &bytes, 3)?;

let loaded = upsave::load_saveable::<GameState>(
    "slot1.sav",
    &migrations,
    &upsave::LoadOptions::default(),
)?;
assert_eq!(loaded.value.player, "Ada");
```

When `GameState` changes, compilation fails until you run `upsave makemigrations` to generate the next migration step.

## JSON saves in Godot

Files are saved in binary unless `format` says otherwise. To read a save in a text editor while debugging:

```gdscript
kit.format = Upsave.FORMAT_JSON
kit.compression = Upsave.COMPRESSION_NONE  # otherwise the whole JSON file is compressed
```

- Loading recognizes the format from the file: `format` can change at any time, and old files still load and migrate. A file rewritten by a migration keeps its format.
- With `keys` set the file is encrypted, so it is not readable even in JSON.
- A file edited by hand does not load: its digest no longer matches (`ERR_DIGEST_MISMATCH`).
- JSON has no infinite or NaN numbers: saving them gives `ERR_ENCODE`, while binary keeps them.

## Encryption in Godot

Set `keys` (id `0`-`255` to 32 bytes) and `key_id`, the key that encrypts the files saved:

```gdscript
var kit := Upsave.new()
kit.migrations = load("res://upsave/migrations/index.tres")
kit.keys = {1: OLD_KEY, 2: NEW_KEY}  # PackedByteArray of 32 random bytes each
kit.key_id = 2
kit.save("user://slot1.sav", data, {"slot_name": "Slot 1"})
var result := kit.load("user://slot1.sav", {})  # ERR_DECRYPT_FAILED if the key is missing or wrong
```

- Generate a key once with `Crypto.new().generate_random_bytes(32).hex_encode()` and turn it back into bytes with `hex_decode()`.
- To change the key, add the new one and point `key_id` to it: files of the old keys still load, and the next save uses the new one.
- A save replaces a file that no key decrypts, damaged or of a missing key, only after copying it to `<path>.key<id>.bak`: the good backups stay. A second copy goes to `<path>.key<id>.bak2`, the only one replaced later.
- Files saved in clear still load with `keys` set. A file in clear can therefore replace an encrypted one unnoticed.
- The editor panel and `cli.gd` never ask for keys, so they cannot migrate encrypted saves: call `migrate_folder` from the game.
- `load`, `load_or_recover`, `save_meta`, `migrate_folder` and `SaveSlots` use the same keys. `read_meta` needs none: the metadata is always readable by anyone, and `read_meta` does not authenticate it; loading or updating an encrypted file does.

**The key ships inside the game, so an expert can extract it** and then read or forge the saves. Encryption stops casual editing, not a determined player: do not rely on it to protect secrets or to prevent cheating.

## Background saving in Godot

`save` runs synchronously and stays the default (including in `Autosave`). To keep compression, encryption, backup verification, and disk `fsync` off the main thread, call `save_async` (or `SaveSlots.save_async`), which returns a `SaveRequest` handle:

```gdscript
var kit := Upsave.new()
kit.migrations = load("res://upsave/migrations/index.tres")
var result: UpsaveResult = await kit.save_async("user://slot1.sav", data, {"slot_name": "Slot 1"}).wait()
if result.error != Upsave.OK:
    push_error("Save failed: %s" % result.message)
```

- `save_async` snapshots `data` and `meta` on the main thread, so mutating them afterward does not affect the save. The worker thread never touches Godot objects.
- Each pending background save keeps its snapshot in memory until it finishes writing to disk.
- `await request.wait()` always yields the `UpsaveResult` on the main thread, whether the save is still pending or already finished, including on snapshot or I/O errors; once finished, the outcome is also readable on the read-only `result` property. Pending requests are kept alive until delivery even if `kit` or the request handle is dropped; if a save fails and nobody awaited or connected to it, the error is logged with `push_error`.
- Consecutive `save_async` calls run in FIFO order on a single worker thread: backups rotate cleanly, the newest save wins, and each request gets its own result.
- Calling `save` or `save_async` from inside a migration callback is refused with `ERR_ENCODE` so a migration rewrite cannot overwrite it.
- Every synchronous file operation (`save`, `load`, `load_or_recover`, `read_meta`, `save_meta`, `verify`, `migrate_folder`, `SaveSlots.list`, `SaveSlots.delete`) waits for all pending background saves before running. `flush()` waits globally for all pending saves and delivers their results; `is_saving()` reports whether any background save is still pending.
- Without a `SceneTree` (or if the worker thread cannot start), `save_async` falls back to saving synchronously while still delivering the result through the returned `SaveRequest`.
- If the game closes while background saves are queued or running, shutdown finishes the queue on disk and logs any undelivered errors.

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| [`upsave`](crates/upsave) | Save engine and optional `upsave` CLI (`init`, `makemigrations`, `migrate`, `inspect`, `verify`) |
| [`upsave-derive`](crates/upsave-derive) | Proc-macros `#[derive(Saveable)]`, `#[derive(Frozen)]`, and `include_migrations!` |

## Feature Flags (`upsave`)

| Feature | Description |
| --- | --- |
| `cli` | Build the `upsave` command with all save formats and encryption |
| `zstd` | Enable `Compression::Small` (zstd) |
| `ron` | Enable RON text format |
| `msgpack` | Enable MessagePack format |
| `toml` | Enable TOML text format |
| `encrypt` | Enable XChaCha20-Poly1305 encryption (`KeyRing`, `*_encrypted` helpers) |
| `glam` | Implement `Saveable` for `glam` math types |

## License

Licensed under the [MIT License](LICENSE).
