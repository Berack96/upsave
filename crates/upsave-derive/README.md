# upsave-derive

[![crates.io](https://img.shields.io/crates/v/upsave-derive.svg)](https://crates.io/crates/upsave-derive)
[![docs.rs](https://docs.rs/upsave-derive/badge.svg)](https://docs.rs/upsave-derive)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Procedural macros for [upsave](https://crates.io/crates/upsave). Add both
packages to a game that uses the macros.

```sh
cargo add upsave upsave-derive
```

```rust
use upsave::Saveable;
use upsave_derive::Saveable;

#[derive(Saveable)]
pub struct Player {
    pub name: String,
    pub level: u32,
}

fn main() {
    let schema = Player::schema();
    assert!(schema.types.contains_key("Player"));
}
```

- `Saveable` describes the saved schema for a struct or enum and checks it
  against the latest snapshot when one is present. Use Serde derives as well
  when passing your types to `upsave::encode_saveable` or `upsave::decode_saveable`.
- `Frozen` implements conversion to and from `upsave::Value` for the types used
  in Rust migrations.
- `upsave_derive::include_migrations!("upsave/migrations")` loads a migration
  chain from a path relative to the game package and validates its snapshots
  at compile time.

Licensed under the MIT license. See [LICENSE](LICENSE).
