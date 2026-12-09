# upsave-cli

[![crates.io](https://img.shields.io/crates/v/upsave-cli.svg)](https://crates.io/crates/upsave-cli)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](../../LICENSE)

Command-line tool for [`upsave`](https://crates.io/crates/upsave): initialize migrations, generate migration files from schema diffs, bulk-migrate save folders, and inspect or verify save files.

## Installation

```bash
cargo install upsave-cli
```

## Commands

```bash
upsave init <root type>        # scaffold upsave/migrations, tests/upsave.rs, and build.rs
upsave makemigrations [name]   # diff current schema against latest snapshot and generate migration
upsave migrate <folder> [--dry-run] [--allow-destructive]
upsave inspect <file>          # print header and metadata of a save file
upsave verify <file>           # verify header checksum and payload digest
```

## License

Licensed under the [MIT License](../../LICENSE).
