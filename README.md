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

Add `upsave` to your crate and install the CLI tool:

```bash
cargo add upsave
cargo install upsave-cli
```

## Quick Start

1. Derive `Saveable` on your save state:

```rust
use serde::{Deserialize, Serialize};
use upsave::Saveable;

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
let migrations = upsave::include_migrations!("upsave/migrations")?;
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

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| [`upsave`](crates/upsave) | Main Rust facade (`upsave-core` + `upsave-derive`) |
| [`upsave-core`](crates/upsave-core) | Container, formats, digests, encryption, and migration engine |
| [`upsave-derive`](crates/upsave-derive) | Proc-macros `#[derive(Saveable)]`, `#[derive(Frozen)]`, and `include_migrations!` |
| [`upsave-cli`](crates/upsave-cli) | `upsave` CLI (`init`, `makemigrations`, `migrate`, `inspect`, `verify`) |

## Feature Flags (`upsave-core`)

| Feature | Description |
| --- | --- |
| `zstd` | Enable `Compression::Small` (zstd) |
| `ron` | Enable RON text format |
| `msgpack` | Enable MessagePack format |
| `toml` | Enable TOML text format |
| `encrypt` | Enable XChaCha20-Poly1305 encryption (`KeyRing`, `*_encrypted` helpers) |
| `glam` | Implement `Saveable` for `glam` math types (also forwarded by `upsave`) |

## License

Licensed under the [MIT License](LICENSE).
