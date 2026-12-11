//! Errors from loading and checking a config bundle.

use thiserror::Error;

use crate::cel::CelError;

/// A bundle could not be loaded or validated.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// A file could not be read.
    #[error("reading {path}: {source}")]
    Read {
        /// Path that failed.
        path: String,
        /// OS error.
        #[source]
        source: std::io::Error,
    },
    /// YAML did not match the typed bundle.
    #[error("parsing {path}: {source}")]
    Parse {
        /// Path that failed.
        path: String,
        /// YAML error. Unknown keys are rejected.
        #[source]
        source: serde_yaml::Error,
    },
    /// Cross-references or formulas failed.
    #[error("config is invalid: {0}")]
    Invalid(String),
    /// A JSON Schema rejected a file.
    #[error("schema {file}: {detail}")]
    Schema {
        /// Schema file stem.
        file: String,
        /// Validator message.
        detail: String,
    },
    /// A formula failed to compile.
    #[error(transparent)]
    Cel(#[from] CelError),
    /// JSON conversion of a bundle failed.
    #[error("json: {0}")]
    Json(String),
}
