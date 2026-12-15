//! Uploads pastes to a pastry server.

mod client;
mod error;
mod multipart;

pub use client::Client;
pub use client::DeviceLogin;
pub use client::NewPaste;
pub use client::ServerUrl;
pub use client::UploadFile;
pub use client::DeviceToken;
pub use error::ClientError;
pub use error::ParseServerUrlError;
