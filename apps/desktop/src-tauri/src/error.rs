//! The error type returned by every command: a user-facing message.

use serde::{Serialize, Serializer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError(String);

impl CommandError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CommandError {}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

macro_rules! impl_from_display {
    ($($t:ty),* $(,)?) => {
        $(impl From<$t> for CommandError {
            fn from(err: $t) -> Self {
                Self(err.to_string())
            }
        })*
    };
}

impl_from_display!(
    holycrop_core::media::MediaError,
    holycrop_core::media::UrlError,
    holycrop_core::media::TimecodeError,
    holycrop_core::profile::ProfileError,
    holycrop_core::batch::BatchError,
    holycrop_core::source::SourceError,
    holycrop_core::detect::DetectError,
    holycrop_core::models::ModelError,
    holycrop_core::export::ExportError,
    holycrop_outputs::OutputError,
    holycrop_outputs::obs::ObsError,
    tauri::Error,
    std::io::Error,
);

pub type CommandResult<T> = Result<T, CommandError>;
