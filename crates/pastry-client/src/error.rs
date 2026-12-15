#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("could not generate a multipart boundary: {0}")]
    Random(getrandom::Error),

    #[error("the request to the server failed: {0}")]
    Http(ureq::Error),

    #[error("the server answered {status}: {message}")]
    Status { status: u16, message: String },

    #[error("the server's response could not be read: {0}")]
    Response(serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("server URL {text:?} is not an http:// or https:// URL with a host and no query or fragment")]
pub struct ParseServerUrlError {
    pub text: String,
}
