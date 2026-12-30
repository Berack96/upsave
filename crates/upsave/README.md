# upsave

Upsave is a Rust save system for games with versioned migrations. It supports
schema checks, compressed saves, atomic writes, and backup recovery.

## Use in a Rust game

```sh
cargo add upsave upsave-derive
cargo add serde --features derive
```

```rust
use serde::{Deserialize, Serialize};
use upsave::{
    Compression, LoadOptions, Meta, Migration, Migrations, Saveable,
    decode_saveable, encode_saveable,
};
use upsave_derive::Saveable;

#[derive(Debug, PartialEq, Saveable, Serialize, Deserialize)]
struct Player {
    name: String,
    level: u32,
}

fn main() -> upsave::Result<()> {
    let migrations = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: Player::schema(),
        destructive: false,
        migrate: None,
    }])?;
    let player = Player { name: "Ada".into(), level: 1 };
    let bytes = encode_saveable(&player, &Meta::default(), Compression::Fast, &migrations)?;
    let loaded = decode_saveable::<Player>(&bytes, &migrations, &LoadOptions::default())?;
    assert_eq!(loaded.value, player);
    Ok(())
}
```

For save files on disk, use `write_with_backups` and `load_saveable`; for encrypted files, use
`write_with_backups_encrypted`, which can check the previous file before keeping it as a backup.

## Command line

```sh
cargo install upsave --features cli
```

Run `upsave init your_game::Player` from your game package, replacing the argument
with a public type from your library. Then run `upsave makemigrations` to create
the initial schema snapshot. Rerun it when the schema changes and review the
generated Rust migration before applying it.

`upsave inspect <file>` prints the header and metadata, and
`upsave verify <file>` checks the file's integrity. Use
`upsave migrate <folder> --dry-run` to preview a bulk migration.

Licensed under the MIT license. See [LICENSE](LICENSE).
