//! The pastry web server: accepts uploads and shows pastes in a browser.

mod ago;
mod app;
mod auth;
mod backup;
mod blobs;
mod card;
mod crypto;
mod db;
mod devices;
mod error;
mod frame;
mod guess;
mod highlight;
mod markdown;
mod pages;
mod paste;
mod range;
mod sniff;
mod store;
mod tree;
mod upload;
mod view;

pub use app::ServerConfig;
pub use app::app;
pub use blobs::S3Config;
pub use blobs::StorageConfig;
pub use error::StartError;
pub use auth::MasterToken;
