use std::io;

use serde::Serialize;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: false,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_ARGUMENT", message)
    }

    pub fn busy() -> Self {
        Self {
            code: "BUSY",
            message: "Storage or server is busy. Retry the call.".into(),
            retryable: true,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        if matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        ) {
            return Self::busy();
        }
        Self::new(
            "STORAGE_ERROR",
            "SQLite operation failed. Check permissions, disk space and database integrity.",
        )
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        let message = match error.kind() {
            io::ErrorKind::AlreadyExists => "Destination already exists. Choose a new directory.",
            io::ErrorKind::NotFound => "A required file or directory was not found.",
            io::ErrorKind::PermissionDenied => "Filesystem permission denied.",
            _ => "Filesystem operation failed.",
        };
        Self::new("IO_ERROR", message)
    }
}
