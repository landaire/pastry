//! Types shared by the pastry server and its clients.

mod api;
mod error;
mod id;

pub use api::CreatedPaste;
pub use api::DEVICE_POLL_PATH;
pub use api::DEVICE_START_PATH;
pub use api::DevicePollRequest;
pub use api::DevicePollResponse;
pub use api::DeviceStartRequest;
pub use api::DeviceStartResponse;
pub use api::LinkPreview;
pub use api::MAX_FILES;
pub use api::UPLOAD_PATH;
pub use api::Visibility;
pub use api::field;
pub use error::ParseIdError;
pub use error::ParseLinkPreviewError;
pub use error::ParseVisibilityError;
pub use id::PasteId;
pub use id::PasteSecret;
pub use id::PublicId;
