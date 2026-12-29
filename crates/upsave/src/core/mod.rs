//! Container, formats, digests, encryption and migration engine of upsave.

mod base64;
mod canonical;
mod container;
mod diff;
mod error;
mod exact;
mod file;
mod frozen;
mod json;
mod migrate;
mod saveable;
mod schema;
mod value;

#[doc(hidden)]
pub use container::encode_payload as encode_binary_payload;
#[cfg(feature = "encrypt")]
#[doc(hidden)]
pub use container::encode_payload_encrypted as encode_binary_payload_encrypted;
pub use container::{
    CONTAINER_VERSION, Compression, DEFAULT_MAX_PAYLOAD, Format, HEADER_LEN, Header, Limits,
    Loaded, MAGIC, Meta, decode, decode_with, encode, encode_with, read_meta, read_meta_with,
    replace_meta, replace_meta_with, verify, verify_with,
};
#[cfg(feature = "encrypt")]
pub use container::{
    KeyRing, decode_encrypted, encode_encrypted, encode_encrypted_with, key_id,
    replace_meta_encrypted,
};
pub use diff::{FieldsDiff, SchemaDiff, TypeChange, TypeDiff, VariantsDiff, compatible};
pub use error::{Error, Result};
pub use file::{
    Source, backup_path, load_or_recover, load_or_recover_with, save_meta, save_meta_with,
    write_atomic, write_with_backups, write_with_backups_with,
};
#[cfg(feature = "encrypt")]
pub use file::{load_or_recover_encrypted, save_meta_encrypted, write_with_backups_encrypted};
pub use frozen::{Frozen, migrate_frozen, take_field};
pub use migrate::{
    FolderReport, LoadOptions, MigrateFn, Migration, Migrations, decode_dynamic, encode_dynamic,
    encode_dynamic_with, load_dynamic, migrate_folder, version_backup_path,
};
#[cfg(feature = "encrypt")]
pub use migrate::{
    decode_dynamic_encrypted, encode_dynamic_encrypted, load_dynamic_encrypted,
    migrate_folder_encrypted,
};
pub use saveable::{
    Registry, Rename, Saveable, decode_saveable, distinct_names, encode_saveable,
    encode_saveable_with, load_saveable, opaque, same_name,
};
pub use schema::{Field, Schema, Type, TypeDef, Variant};
#[doc(hidden)]
pub use value::Fail;
pub use value::{Value, decode_value, decode_value_with, encode_value};
