use std::io;

/// Errors of upsave.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file does not start with `UPSV`: it is not an upsave file.
    #[error("not an upsave file")]
    WrongMagic,
    /// The header checksum does not match: a header field is corrupted.
    #[error("the header of the file is corrupted")]
    HeaderCorrupted,
    /// Container version, format or compression unknown to this build.
    #[error("unsupported container version, format or compression")]
    UnsupportedContainer,
    /// Metadata or payload corrupted, truncated or edited.
    #[error("the content of the file is corrupted")]
    DigestMismatch,
    /// The payload is encrypted and the key is missing or wrong.
    #[error("the file cannot be decrypted")]
    DecryptFailed,
    /// The uncompressed payload, or the dynamic values decoded from it, would take more than
    /// `Limits::max_payload` bytes.
    #[error("the data takes more than the limit of {limit} bytes")]
    PayloadTooLarge { limit: usize },
    /// The schema is not valid: the message says why.
    #[error("invalid schema: {0}")]
    InvalidSchema(String),
    /// The file was written with a schema other than the snapshot of its version.
    #[error("the file does not match the schema of its version")]
    SchemaMismatch,
    /// The file was written by a newer version of the game.
    #[error("the file has version {version}, newer than the latest known {latest}")]
    FutureSchema { version: u16, latest: u16 },
    /// The chain has no migration for this version.
    #[error("migration {version} is missing")]
    MissingMigration { version: u16 },
    /// The chain has this version twice.
    #[error("migration {version} is declared twice")]
    DuplicateMigration { version: u16 },
    /// The chain to the latest version loses data: version and name of each step that does.
    #[error("the update of the file loses data: {migrations:?}")]
    DestructiveMigrationBlocked { migrations: Vec<(u16, String)> },
    /// A migration failed, or returned a value that does not match its schema.
    #[error("migration {version} failed: {message}")]
    MigrationFailed { version: u16, message: String },
    /// The data could not be serialized.
    #[error("cannot encode the data: {0}")]
    Encode(String),
    /// Metadata or payload intact but not readable as the expected type.
    #[error("cannot decode the data: {0}")]
    Decode(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
