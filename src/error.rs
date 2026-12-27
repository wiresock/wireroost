//! API error: a status code and a short explanation in JSON.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
        }
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, message)
    }
}

/// The disk filled up during a write (SQLITE_FULL).
pub fn is_disk_full(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull)
}

impl ApiError {
    /// A write error that has its own text for a full disk: the generic
    /// 'the write was not done' does not tell the agent what exactly was not saved.
    pub fn write_failed(e: rusqlite::Error, when_disk_full: &str) -> Self {
        if is_disk_full(&e) {
            tracing::error!(error = %e, "SQLite error");
            return Self::new(StatusCode::INSUFFICIENT_STORAGE, when_disk_full);
        }
        e.into()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        // The SQLite error text holds no message bodies, only a description of the failure.
        tracing::error!(error = %e, "SQLite error");
        // The disk filled up during a write. This happens when other files took the
        // space and the threshold did not trigger because of free pages in the database:
        // the WAL still needs space on the disk itself. A retry will not help,
        // so the reply is the same as for the free-space threshold. Reading really
        // does work then: the first read of a chat needs no write (see
        // `db::fetch_new`), and an acknowledgement has its own text (see `db::ack`).
        if is_disk_full(&e) {
            return ApiError::new(
                StatusCode::INSUFFICIENT_STORAGE,
                "no space left on the server disk: the write was not done, reading still works",
            );
        }
        ApiError::unavailable("temporary storage error, try again later")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "error": self.message }).to_string();
        // An error stays out of caches like any other answer: the next
        // call may well succeed.
        (
            self.status,
            [
                (axum::http::header::CONTENT_TYPE, "application/json"),
                (axum::http::header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response()
    }
}
