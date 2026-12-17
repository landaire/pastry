use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::time::Duration;

use axum::extract::multipart::MultipartError;
use axum::http::StatusCode;
use pastry_core::ParseLinkPreviewError;
use pastry_core::ParseVisibilityError;

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("sealed data failed authentication")]
    Authentication,
}

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("SQLite operation failed")]
    Sqlite(#[from] rusqlite::Error),

    #[error("a thread panicked while holding the database connection")]
    Poisoned,

    #[error("row number {number} is not a positive paste number")]
    RowNumber { number: i64 },

    #[error("stored time {seconds} is out of range")]
    Timestamp { seconds: i64 },

    #[error("the database failed its integrity check: {result}")]
    Integrity { result: String },
}

#[derive(Debug, thiserror::Error)]
pub enum DeviceLoginError {
    #[error("too many device logins are waiting for approval")]
    TooManyRequests,

    #[error("a thread panicked while holding the device logins")]
    Poisoned,

    #[error("the clock is out of range")]
    Clock,

    #[error("could not draw random bytes")]
    Random(#[source] getrandom::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("object storage operation failed")]
    ObjectStore(#[from] object_store::Error),

    #[error("could not prepare directory {path:?}")]
    Directory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("object {path} is shorter than its manifest says")]
    Truncated { path: String },

    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Database(#[from] DatabaseError),

    #[error(transparent)]
    Blob(#[from] BlobError),

    #[error("a paste manifest is malformed")]
    Manifest(#[from] serde_json::Error),

    #[error(transparent)]
    Crypto(#[from] CryptoError),

    #[error("could not draw random bytes")]
    Random(#[from] getrandom::Error),

    #[error("a background task failed")]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("the upload is not valid multipart/form-data: {0}")]
    Multipart(#[from] MultipartError),

    #[error("the {field} field is longer than {limit} bytes")]
    FieldTooLong { field: &'static str, limit: usize },

    #[error("the {field} field is not UTF-8")]
    FieldEncoding { field: &'static str },

    #[error("the {field} field must come before the files")]
    FieldOrder { field: &'static str },

    #[error(transparent)]
    Visibility(#[from] ParseVisibilityError),

    #[error(transparent)]
    Preview(#[from] ParseLinkPreviewError),

    #[error("unknown language {token:?}")]
    UnknownLanguage { token: String },

    #[error("a paste holds at most {limit} files")]
    TooManyFiles { limit: usize },

    #[error("the paste has no files and no text")]
    Empty,

    #[error("the paste could not be stored")]
    Store(#[from] StoreError),

    #[error("a background task failed")]
    Task(#[from] tokio::task::JoinError),
}

impl From<BlobError> for UploadError {
    fn from(error: BlobError) -> Self {
        Self::Store(StoreError::Blob(error))
    }
}

impl UploadError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Multipart(error) => error.status(),
            Self::FieldTooLong { .. }
            | Self::FieldEncoding { .. }
            | Self::FieldOrder { .. }
            | Self::Visibility(_)
            | Self::Preview(_)
            | Self::UnknownLanguage { .. }
            | Self::TooManyFiles { .. }
            | Self::Empty => StatusCode::BAD_REQUEST,
            Self::Store(_) | Self::Task(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ViewError {
    #[error("the paste could not be loaded")]
    Store(#[from] StoreError),

    #[error("could not read a file of the paste")]
    Blob(#[from] BlobError),

    #[error("a text file is not UTF-8")]
    Encoding,

    #[error("a background task failed")]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Debug, thiserror::Error)]
pub enum CardError {
    #[error("the card is not valid SVG")]
    Svg(#[from] resvg::usvg::Error),

    #[error("could not allocate the card's canvas")]
    Canvas,

    #[error("could not encode the card as PNG")]
    Png(#[from] png::EncodingError),
}

/// ffmpeg's messages are not kept, because they may quote the address of a
/// private paste.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("could not start ffmpeg")]
    Start(#[source] io::Error),

    #[error("could not send the input script to ffmpeg")]
    Script(#[source] io::Error),

    #[error("could not wait for ffmpeg")]
    Wait(#[source] io::Error),

    #[error("ffmpeg took longer than {limit:?}")]
    Timeout { limit: Duration },

    #[error("ffmpeg exited with {status}")]
    Failed { status: ExitStatus },

    #[error("ffmpeg produced no frame")]
    NoFrame,
}

#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error("could not read the file")]
    Blob(#[from] BlobError),

    #[error("could not highlight the text")]
    Highlight(#[from] syntect::Error),

    #[error("could not draw the preview image")]
    Card(#[from] CardError),

    #[error("a background task failed")]
    Task(#[from] tokio::task::JoinError),
}

/// Why a Mermaid diagram in a Markdown file is shown as code instead.
#[derive(Debug, thiserror::Error)]
pub enum DiagramError {
    #[error("the document has more than {limit} diagrams")]
    TooMany { limit: usize },

    #[error("it is longer than {limit} bytes")]
    TooLarge { limit: usize },

    #[error("it has {elements} nodes and edges, more than the {limit} this page can still draw")]
    TooComplex { elements: usize, limit: usize },

    #[error("its drawing is larger than the {limit} bytes this page can still show")]
    ImageTooLarge { limit: usize },

    #[error(transparent)]
    Invalid(#[from] mermaid_rs_renderer::ParseError),

    #[error("the renderer failed on it")]
    Panicked,
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error(transparent)]
    Database(#[from] DatabaseError),

    #[error(transparent)]
    Blob(#[from] BlobError),

    #[error("could not use the backup file {path:?}")]
    File {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("a background task failed")]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("could not create the data directory {path:?}")]
    DataDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not start the syntax highlighter")]
    Highlighter(#[from] syntect::Error),

    #[error("could not open the paste store")]
    Store(#[from] StoreError),

    #[error("could not restore the database from object storage")]
    Restore(#[from] BackupError),
}
