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
    /// The decompressed payload would be larger than `Limits::max_payload`.
    #[error("the data is larger than the limit of {limit} bytes")]
    PayloadTooLarge { limit: usize },
    /// The schema is not valid: the message says why.
    #[error("invalid schema: {0}")]
    InvalidSchema(String),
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
