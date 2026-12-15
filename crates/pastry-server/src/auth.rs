//! Browser sessions. The master token unlocks a browser, which receives a
//! signed session cookie. The website shows the upload form, approves device
//! logins, and revokes devices only for a browser that holds one. Devices
//! upload with their own tokens; see `devices`.

use std::sync::Arc;

use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::header::AUTHORIZATION;
use axum::http::header::COOKIE;
use hmac::Hmac;
use hmac::KeyInit;
use hmac::Mac;
use jiff::Timestamp;
use sha2::Digest;
use sha2::Sha256;

/// The `__Host-` prefix makes browsers refuse the cookie unless it is secure,
/// set by this host, and scoped to the whole site.
const SESSION_COOKIE: &str = "__Host-pastry-session";

const SESSION_SECONDS: i64 = 30 * 24 * 60 * 60;

/// The master token, which only unlocks browsers.
#[derive(Clone)]
pub struct MasterToken {
    token: Arc<str>,
    digest: [u8; 32],
}

impl MasterToken {
    pub fn new(token: &str) -> Option<Self> {
        let token = token.trim();
        if token.is_empty() {
            return None;
        }

        Some(Self { token: Arc::from(token), digest: Sha256::digest(token.as_bytes()).into() })
    }

    /// Compares digests of equal length, so the time taken reveals neither
    /// where the inputs differ nor the token's length.
    fn matches(&self, offered: &str) -> bool {
        let offered: [u8; 32] = Sha256::digest(offered.trim().as_bytes()).into();

        self.digest.iter().zip(offered).fold(0u8, |difference, (a, b)| difference | (a ^ b)) == 0
    }
}

/// Issues and checks session cookies. Sessions are signed with the master
/// token, so replacing the token ends every session.
pub struct Auth {
    token: MasterToken,
}

impl Auth {
    pub fn new(token: MasterToken) -> Self {
        Self { token }
    }

    pub fn accepts_token(&self, offered: &str) -> bool {
        self.token.matches(offered)
    }

    pub fn has_session(&self, headers: &HeaderMap, now: Timestamp) -> bool {
        cookie(headers, SESSION_COOKIE).is_some_and(|value| self.verify_session(value, now))
    }

    /// A `Set-Cookie` value for a session that lasts 30 days from `now`.
    pub fn session_cookie(&self, now: Timestamp) -> HeaderValue {
        let expires = now.as_second() + SESSION_SECONDS;
        let signature = hex(&self.sign(expires));
        let value = format!("{SESSION_COOKIE}={expires}.{signature}; Path=/; Max-Age={SESSION_SECONDS}; HttpOnly; Secure; SameSite=Strict");

        // The value is digits, hexadecimal digits, and fixed ASCII text.
        HeaderValue::from_str(&value).expect("a session cookie is ASCII")
    }

    pub fn cleared_cookie() -> HeaderValue {
        HeaderValue::from_static("__Host-pastry-session=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Strict")
    }

    fn verify_session(&self, value: &str, now: Timestamp) -> bool {
        let Some((expires, signature)) = value.split_once('.') else {
            return false;
        };
        let Ok(expires) = expires.parse::<i64>() else {
            return false;
        };
        let Some(signature) = unhex(signature) else {
            return false;
        };
        if expires <= now.as_second() {
            return false;
        }

        self.mac(expires).verify_slice(&signature).is_ok()
    }

    fn sign(&self, expires: i64) -> Vec<u8> {
        self.mac(expires).finalize().into_bytes().to_vec()
    }

    fn mac(&self, expires: i64) -> Hmac<Sha256> {
        // HMAC accepts a key of any length.
        let mut mac = Hmac::<Sha256>::new_from_slice(self.token.token.as_bytes()).expect("HMAC takes keys of any length");
        mac.update(b"pastry session v1 ");
        mac.update(&expires.to_be_bytes());

        mac
    }
}

/// The token of an `Authorization: Bearer` header.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer ")).map(str::trim)
}

/// The value of the cookie `name`, from any `Cookie` header.
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }

    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(token: &str) -> Auth {
        Auth::new(MasterToken::new(token).unwrap())
    }

    fn headers(cookie_header: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_str(cookie_header).unwrap());

        headers
    }

    /// The `name=value` part of a `Set-Cookie` value.
    fn cookie_pair(set_cookie: &HeaderValue) -> String {
        set_cookie.to_str().unwrap().split(';').next().unwrap().to_owned()
    }

    #[test]
    fn sessions_are_accepted_until_they_expire() {
        let auth = auth("secret");
        let now = Timestamp::from_second(1_000_000).unwrap();
        let pair = cookie_pair(&auth.session_cookie(now));

        let later = Timestamp::from_second(1_000_000 + SESSION_SECONDS - 1).unwrap();
        let expired = Timestamp::from_second(1_000_000 + SESSION_SECONDS).unwrap();

        assert!(auth.has_session(&headers(&format!("theme=dark; {pair}")), later));
        assert!(!auth.has_session(&headers(&pair), expired));
    }

    #[test]
    fn forged_and_foreign_sessions_are_refused() {
        let now = Timestamp::from_second(1_000_000).unwrap();
        let pair = cookie_pair(&auth("secret").session_cookie(now));
        let (name, value) = pair.split_once('=').unwrap();
        let (expires, signature) = value.split_once('.').unwrap();
        let extended = format!("{name}={}.{signature}", expires.parse::<i64>().unwrap() + 1);

        assert!(!auth("other token").has_session(&headers(&pair), now));
        assert!(!auth("secret").has_session(&headers(&extended), now));
        assert!(!auth("secret").has_session(&headers(&format!("{name}=garbage")), now));
        assert!(!auth("secret").has_session(&HeaderMap::new(), now));
    }

    #[test]
    fn the_master_token_must_match_exactly() {
        let auth = auth("secret");

        assert!(auth.accepts_token("secret"));
        assert!(auth.accepts_token(" secret\n"));
        assert!(!auth.accepts_token("secre"));
        assert!(!auth.accepts_token("secrets"));
    }
}
