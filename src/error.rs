use serde::Serialize;
use std::{fmt, io, path::PathBuf};

/// The failed discovery operation. `InspectFile` identifies a candidate already
/// observed as a regular JSONL file, so consumers can apply their metadata policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiscoverOperation {
    DirectoryMetadata,
    ReadDirectory,
    ReadEntry,
    FileType,
    InspectFile,
}

#[derive(Debug)]
pub struct DiscoverError {
    pub agent: crate::Agent,
    pub operation: DiscoverOperation,
    pub path: PathBuf,
    pub source: io::Error,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum ReadError {
    Io(io::Error),
    TooLarge {
        limit: u64,
    },
    InvalidOptions(&'static str),
    Format(LineErrorKind),
    #[cfg(feature = "native-database")]
    Database(rusqlite::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum LineErrorKind {
    InvalidJson,
    InvalidUtf8,
    TooLong,
    MissingField(&'static str),
    InvalidField(String),
    CounterRegression,
    LostUsageBaseline,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum StreamError {
    Line {
        line_no: u64,
        byte_start: u64,
        kind: LineErrorKind,
    },
    Io(io::Error),
    TooLarge {
        limit: u64,
    },
    SnapshotTruncated {
        expected: u64,
        actual: u64,
    },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(_) => write!(f, "cannot open session file"),
            Self::TooLarge { limit } => write!(f, "session exceeds {limit} byte limit"),
            Self::InvalidOptions(msg) => write!(f, "invalid read options: {msg}"),
            Self::Format(kind) => write!(f, "invalid session format: {kind:?}"),
            #[cfg(feature = "native-database")]
            Self::Database(_) => write!(f, "cannot read session database"),
        }
    }
}
impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            #[cfg(feature = "native-database")]
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}
impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Line { line_no, kind, .. } => write!(f, "session line {line_no}: {kind:?}"),
            Self::Io(_) => write!(f, "session read failed"),
            Self::TooLarge { limit } => write!(f, "session exceeds {limit} byte limit"),
            Self::SnapshotTruncated { expected, actual } => {
                write!(f, "snapshot requires {expected} bytes; read {actual}")
            }
        }
    }
}
impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}
