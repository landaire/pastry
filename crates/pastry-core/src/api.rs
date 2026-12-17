use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde::Serialize;

use crate::error::ParseLinkPreviewError;
use crate::error::ParseVisibilityError;
use crate::id::PasteId;

/// Path that accepts `multipart/form-data` uploads and answers with a
/// JSON [`CreatedPaste`]. Uploads need an `Authorization: Bearer` token.
pub const UPLOAD_PATH: &str = "/api/pastes";

/// Most files one paste holds.
pub const MAX_FILES: usize = 500;

/// Field names of an upload form.
pub mod field {
    /// One file of the paste. The part's file name names the file. A relative
    /// path such as `src/main.rs` puts the file in a directory.
    pub const FILE: &str = "file";

    /// Text typed into the web form, uploaded as a file named by [`NAME`].
    pub const TEXT: &str = "text";

    /// File name for the [`TEXT`] field.
    pub const NAME: &str = "name";

    pub const TITLE: &str = "title";

    /// Highlighting language applied to every text file, such as `rust` or `py`.
    pub const LANGUAGE: &str = "language";

    /// `public` or `private`. Pastes are private when it is absent. It must
    /// precede the file fields, because it decides whether they are encrypted.
    pub const VISIBILITY: &str = "visibility";

    /// `shown` or `hidden`. Link previews on chat and social sites show part
    /// of the paste unless it is `hidden`.
    pub const PREVIEW: &str = "preview";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Sequentially numbered and listed on the front page.
    Public,

    /// Encrypted, and reachable only through the secret in its URL.
    Private,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Visibility {
    type Err = ParseVisibilityError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "public" => Ok(Self::Public),
            "private" => Ok(Self::Private),
            _ => Err(ParseVisibilityError { text: text.to_owned() }),
        }
    }
}

/// Whether a link to the paste unfurls on chat and social sites into a
/// preview of its contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkPreview {
    /// The default, since sharing a link is usually meant to show it.
    #[default]
    Shown,

    /// Sites get the site's name and nothing about the paste.
    Hidden,
}

impl LinkPreview {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::Hidden => "hidden",
        }
    }
}

impl FromStr for LinkPreview {
    type Err = ParseLinkPreviewError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "shown" => Ok(Self::Shown),
            "hidden" => Ok(Self::Hidden),
            _ => Err(ParseLinkPreviewError { text: text.to_owned() }),
        }
    }
}

/// Path where a device asks to be allowed to upload. Answers a
/// [`DeviceStartRequest`] with a [`DeviceStartResponse`].
pub const DEVICE_START_PATH: &str = "/api/device/start";

/// Path where a device asks whether its request was approved. Answers a
/// [`DevicePollRequest`] with a [`DevicePollResponse`].
pub const DEVICE_POLL_PATH: &str = "/api/device/poll";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStartRequest {
    /// Shown when the request is approved, and in the list of devices.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStartResponse {
    /// Secret that the device polls with.
    pub device_code: String,

    /// Short code that the person approving types on the approval page.
    pub user_code: String,

    /// Server path of the approval page. It does not carry the code.
    pub verification_path: String,

    pub expires_in_seconds: u64,
    pub poll_interval_seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePollRequest {
    pub device_code: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum DevicePollResponse {
    Pending,

    /// The device's upload token, given out once.
    Approved { token: String },

    Denied,

    /// The request expired or was never made.
    Expired,
}

/// Response to a successful upload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedPaste {
    pub id: PasteId,
}
