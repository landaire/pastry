use std::fmt;
use std::io::Read;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use pastry_core::CreatedPaste;
use pastry_core::DEVICE_POLL_PATH;
use pastry_core::DEVICE_START_PATH;
use pastry_core::DevicePollRequest;
use pastry_core::DevicePollResponse;
use pastry_core::DeviceStartRequest;
use pastry_core::DeviceStartResponse;
use pastry_core::LinkPreview;
use pastry_core::PasteId;
use pastry_core::UPLOAD_PATH;
use pastry_core::Visibility;
use pastry_core::field;
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::SendBody;
use ureq::tls::TlsConfig;
use ureq::tls::TlsProvider;

use crate::error::ClientError;
use crate::error::ParseServerUrlError;
use crate::multipart::MultipartBuilder;

/// Base URL of a pastry server, without a trailing slash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerUrl(String);

impl ServerUrl {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn paste_url(&self, id: PasteId) -> String {
        format!("{}/{id}", self.0)
    }
}

impl FromStr for ServerUrl {
    type Err = ParseServerUrlError;

    /// Accepts an `http` or `https` URL with a host and an optional path, but
    /// no query or fragment, since paste paths are appended to it.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || ParseServerUrlError { text: text.to_owned() };

        let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).ok_or_else(error)?;
        let authority = rest.split('/').next().unwrap_or_default();
        if authority.is_empty() || rest.contains(['?', '#']) || rest.contains(char::is_whitespace) {
            return Err(error());
        }

        Ok(Self(text.trim_end_matches('/').to_owned()))
    }
}

impl fmt::Display for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A device token, which the server requires for uploads.
#[derive(Clone)]
pub struct DeviceToken(String);

impl DeviceToken {
    pub fn new(token: String) -> Self {
        Self(token)
    }
}

impl fmt::Debug for DeviceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceToken(..)")
    }
}

pub struct UploadFile {
    /// Name shown on the paste. It also selects the highlighting language.
    /// A relative path such as `src/main.rs` puts the file in a directory.
    pub name: Option<String>,
    pub content: Box<dyn Read>,
}

pub struct NewPaste {
    pub title: Option<String>,
    pub visibility: Visibility,
    pub preview: LinkPreview,

    /// Highlighting language for every text file, such as `rust` or `py`.
    pub language: Option<String>,

    pub files: Vec<UploadFile>,
}

pub struct Client {
    agent: Agent,
    server: ServerUrl,
    token: Option<DeviceToken>,
}

impl Client {
    pub fn new(server: ServerUrl, token: Option<DeviceToken>) -> Self {
        // rustls deprecates ring for lacking post-quantum key exchange. The
        // alternative, aws-lc-rs, needs a CMake build of a large C library.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();

        // Error statuses carry the server's explanation in the body.
        let config = Agent::config_builder().tls_config(tls).http_status_as_error(false).build();

        Self { agent: Agent::new_with_config(config), server, token }
    }

    pub fn server(&self) -> &ServerUrl {
        &self.server
    }

    pub fn create(&self, paste: NewPaste) -> Result<PasteId, ClientError> {
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(ClientError::Random)?;
        let boundary: String = nonce.iter().map(|byte| format!("{byte:02x}")).collect();

        let mut body = MultipartBuilder::new(format!("pastry-{boundary}"));
        body.text(field::VISIBILITY, paste.visibility.as_str());
        body.text(field::PREVIEW, paste.preview.as_str());
        if let Some(title) = &paste.title {
            body.text(field::TITLE, title);
        }
        if let Some(language) = &paste.language {
            body.text(field::LANGUAGE, language);
        }
        for file in paste.files {
            body.file(field::FILE, file.name.as_deref(), file.content);
        }

        let mut request = self.agent.post(format!("{}{UPLOAD_PATH}", self.server)).content_type(body.content_type());
        if let Some(DeviceToken(token)) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }

        let mut response = request.send(SendBody::from_owned_reader(body.finish())).map_err(ClientError::Http)?;
        let status = response.status();
        let text = response.body_mut().read_to_string().map_err(ClientError::Http)?;

        if !status.is_success() {
            return Err(ClientError::Status { status: status.as_u16(), message: text.trim().to_owned() });
        }

        let created: CreatedPaste = serde_json::from_str(&text).map_err(ClientError::Response)?;

        Ok(created.id)
    }

    /// Asks the server to let this device upload. A person approves the
    /// request in a browser, and [`Client::poll_device_login`] then returns
    /// the device's token.
    pub fn start_device_login(&self, name: &str) -> Result<DeviceLogin, ClientError> {
        let response: DeviceStartResponse = self.post_json(DEVICE_START_PATH, &DeviceStartRequest { name: name.to_owned() })?;

        Ok(DeviceLogin {
            verification_url: format!("{}{}", self.server, response.verification_path),
            device_code: response.device_code,
            user_code: response.user_code,
            expires_in: Duration::from_secs(response.expires_in_seconds),
            poll_interval: Duration::from_secs(response.poll_interval_seconds),
        })
    }

    pub fn poll_device_login(&self, login: &DeviceLogin) -> Result<DevicePollResponse, ClientError> {
        self.post_json(DEVICE_POLL_PATH, &DevicePollRequest { device_code: login.device_code.clone() })
    }

    fn post_json<Request, Response>(&self, path: &str, request: &Request) -> Result<Response, ClientError>
    where
        Request: Serialize,
        Response: DeserializeOwned,
    {
        let body = serde_json::to_vec(request).map_err(ClientError::Response)?;
        let mut response = self
            .agent
            .post(format!("{}{path}", self.server))
            .content_type("application/json")
            .send(&body[..])
            .map_err(ClientError::Http)?;
        let status = response.status();
        let text = response.body_mut().read_to_string().map_err(ClientError::Http)?;

        if !status.is_success() {
            return Err(ClientError::Status { status: status.as_u16(), message: text.trim().to_owned() });
        }

        serde_json::from_str(&text).map_err(ClientError::Response)
    }
}

/// A device login waiting for approval.
pub struct DeviceLogin {
    device_code: String,

    /// Code to compare with the one the approval page shows.
    pub user_code: String,

    /// Page where a person approves the login.
    pub verification_url: String,

    pub expires_in: Duration,
    pub poll_interval: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_server_urls() {
        let inputs = [
            "https://paste.landaire.net",
            "https://paste.landaire.net/",
            "http://127.0.0.1:8080",
            "https://example.com/pastry/",
            "http://",
            "https:///path",
            "ftp://example.com",
            "https://example.com/?a=1",
            "https://example.com/#top",
            "paste.landaire.net",
        ];

        let results: Vec<String> = inputs
            .iter()
            .map(|input| match input.parse::<ServerUrl>() {
                Ok(url) => format!("{input:?} -> {url}"),
                Err(error) => format!("{input:?} -> error: {error}"),
            })
            .collect();

        insta::assert_snapshot!(results.join("\n"));
    }
}
