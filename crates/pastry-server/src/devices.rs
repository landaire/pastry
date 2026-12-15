//! Device login. A device asks to upload and shows the person a short code.
//! The person opens the approval page in a browser unlocked with the master
//! token, types the code, and approves. The device then receives its own
//! upload token, which the browser can later revoke.
//!
//! The code reaches the approval page only by being typed, never through a
//! link, so a link to someone else's request cannot get it approved.

use std::collections::HashMap;
use std::net::IpAddr;
use std::net::Ipv6Addr;
use std::sync::Mutex;

use jiff::Timestamp;
use sha2::Digest;
use sha2::Sha256;

use crate::error::DeviceLoginError;

/// How long a request waits for approval.
pub const REQUEST_SECONDS: i64 = 10 * 60;

/// How often a device should poll.
pub const POLL_SECONDS: u64 = 2;

/// Requests that may wait at once. Starting a request needs no credentials,
/// so their number is bounded, both in all and for each network.
const MAX_PENDING: usize = 64;
const MAX_PENDING_PER_SOURCE: usize = 3;

/// Letters and digits that are hard to mistake for one another.
const USER_CODE_ALPHABET: &[u8; 28] = b"BCDFGHJKLMNPQRSTVWXZ23456789";

/// A device's upload token. The server keeps only its hash.
pub struct DeviceToken(String);

impl DeviceToken {
    fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)?;

        Ok(Self(format!("pd_{}", hex(&bytes))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// SHA-256 of a device token, which the database stores in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceTokenHash([u8; 32]);

impl DeviceTokenHash {
    pub fn of(token: &str) -> Self {
        Self(Sha256::digest(token.as_bytes()).into())
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Database row number of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceId(i64);

impl DeviceId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// A device allowed to upload.
pub struct Device {
    pub id: DeviceId,
    pub name: DeviceName,
    pub created: Timestamp,
    pub last_used: Option<Timestamp>,
}

/// Name a device gave itself, such as its host name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceName(String);

impl DeviceName {
    pub fn parse(raw: &str) -> Option<Self> {
        const MAX_CHARS: usize = 64;

        let cleaned: String = raw.chars().filter(|character| !character.is_control()).take(MAX_CHARS).collect();
        let trimmed = cleaned.trim();

        (!trimmed.is_empty()).then(|| Self(trimmed.to_owned()))
    }

    pub fn from_stored(name: String) -> Self {
        Self(name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Secret that a device polls with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeviceCode(String);

impl DeviceCode {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Short code shown on the device and on the approval page, as `XXXX-XXXX`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UserCode(String);

impl UserCode {
    /// Accepts the code in any case, with or without its hyphen.
    pub fn parse(text: &str) -> Option<Self> {
        let letters: String = text.chars().filter(|character| *character != '-' && !character.is_whitespace()).collect::<String>().to_ascii_uppercase();
        let valid = letters.len() == 8 && letters.bytes().all(|byte| USER_CODE_ALPHABET.contains(&byte));
        if !valid {
            return None;
        }

        Some(Self(format!("{}-{}", &letters[..4], &letters[4..])))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The network a request came from: an IPv4 address, or the /64 that an
/// IPv6 host is given, so that one host cannot take every slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Source(IpAddr);

impl Source {
    pub fn of(address: IpAddr) -> Self {
        let network = match address.to_canonical() {
            IpAddr::V4(v4) => IpAddr::V4(v4),
            IpAddr::V6(v6) => {
                let segments = v6.segments();
                IpAddr::V6(Ipv6Addr::new(segments[0], segments[1], segments[2], segments[3], 0, 0, 0, 0))
            }
        };

        Self(network)
    }
}

/// A request waiting for approval, as the approval page describes it.
pub struct WaitingDevice {
    pub name: DeviceName,

    /// Address the request came from.
    pub address: IpAddr,

    pub asked: Timestamp,
}

/// What a poll finds.
pub enum PollOutcome {
    Pending,

    /// Approved. The caller creates the device and its token.
    Approved(DeviceName),

    Denied,
    Expired,
}

enum Decision {
    Waiting,
    Approved,
    Denied,
}

struct Request {
    source: Source,
    address: IpAddr,
    asked: Timestamp,
    user_code: UserCode,
    name: DeviceName,
    expires: Timestamp,
    decision: Decision,
}

/// Requests waiting for approval. They are kept in memory, so a restart
/// drops them and the device starts again.
pub struct DeviceLogins {
    requests: Mutex<HashMap<DeviceCode, Request>>,
}

impl DeviceLogins {
    pub fn new() -> Self {
        Self { requests: Mutex::new(HashMap::new()) }
    }

    pub fn start(&self, name: DeviceName, address: IpAddr, now: Timestamp) -> Result<(DeviceCode, UserCode), DeviceLoginError> {
        let source = Source::of(address);
        let mut requests = self.requests.lock().map_err(|_| DeviceLoginError::Poisoned)?;
        requests.retain(|_, request| request.expires > now);
        let from_source = requests.values().filter(|request| request.source == source).count();
        if requests.len() >= MAX_PENDING || from_source >= MAX_PENDING_PER_SOURCE {
            return Err(DeviceLoginError::TooManyRequests);
        }

        let device_code = DeviceCode(hex(&random::<32>()?));
        let user_code = loop {
            let letters: String =
                random::<8>()?.iter().map(|byte| char::from(USER_CODE_ALPHABET[usize::from(*byte) % USER_CODE_ALPHABET.len()])).collect();
            let code = UserCode(format!("{}-{}", &letters[..4], &letters[4..]));
            if !requests.values().any(|request| request.user_code == code) {
                break code;
            }
        };

        let expires = Timestamp::from_second(now.as_second() + REQUEST_SECONDS).map_err(|_| DeviceLoginError::Clock)?;
        let request = Request { source, address, asked: now, user_code: user_code.clone(), name, expires, decision: Decision::Waiting };
        requests.insert(device_code.clone(), request);

        Ok((device_code, user_code))
    }

    /// The device that is waiting with `user_code`.
    pub fn waiting(&self, user_code: &UserCode, now: Timestamp) -> Result<Option<WaitingDevice>, DeviceLoginError> {
        let requests = self.requests.lock().map_err(|_| DeviceLoginError::Poisoned)?;
        let device = requests
            .values()
            .find(|request| &request.user_code == user_code && request.expires > now && matches!(request.decision, Decision::Waiting))
            .map(|request| WaitingDevice { name: request.name.clone(), address: request.address, asked: request.asked });

        Ok(device)
    }

    /// Records the decision. Returns false when no request waits with `user_code`.
    pub fn decide(&self, user_code: &UserCode, approve: bool, now: Timestamp) -> Result<bool, DeviceLoginError> {
        let mut requests = self.requests.lock().map_err(|_| DeviceLoginError::Poisoned)?;
        let request = requests
            .values_mut()
            .find(|request| &request.user_code == user_code && request.expires > now && matches!(request.decision, Decision::Waiting));
        let Some(request) = request else {
            return Ok(false);
        };

        request.decision = if approve { Decision::Approved } else { Decision::Denied };

        Ok(true)
    }

    /// A decided request is removed by the poll that reports it, so its
    /// token is handed out once.
    pub fn poll(&self, device_code: &DeviceCode, now: Timestamp) -> Result<PollOutcome, DeviceLoginError> {
        let mut requests = self.requests.lock().map_err(|_| DeviceLoginError::Poisoned)?;
        let Some(request) = requests.get(device_code) else {
            return Ok(PollOutcome::Expired);
        };
        if request.expires <= now {
            requests.remove(device_code);
            return Ok(PollOutcome::Expired);
        }
        if matches!(request.decision, Decision::Waiting) {
            return Ok(PollOutcome::Pending);
        }

        let Some(request) = requests.remove(device_code) else {
            return Ok(PollOutcome::Expired);
        };
        let outcome = match request.decision {
            Decision::Approved => PollOutcome::Approved(request.name),
            Decision::Denied => PollOutcome::Denied,
            Decision::Waiting => PollOutcome::Pending,
        };

        Ok(outcome)
    }
}

impl Default for DeviceLogins {
    fn default() -> Self {
        Self::new()
    }
}

/// A new token for an approved device, with the hash to store.
pub fn new_device_token() -> Result<(DeviceToken, DeviceTokenHash), getrandom::Error> {
    let token = DeviceToken::generate()?;
    let hash = DeviceTokenHash::of(token.as_str());

    Ok((token, hash))
}

fn random<const N: usize>() -> Result<[u8; N], DeviceLoginError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(DeviceLoginError::Random)?;

    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::net::Ipv4Addr;
    use std::net::Ipv6Addr;

    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    fn name() -> DeviceName {
        DeviceName::parse("laptop").unwrap()
    }

    fn source(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, last))
    }

    #[test]
    fn approval_is_reported_once() {
        let logins = DeviceLogins::new();
        let (device_code, user_code) = logins.start(name(), source(1), at(1000)).unwrap();

        assert!(matches!(logins.poll(&device_code, at(1001)).unwrap(), PollOutcome::Pending));
        assert_eq!(logins.waiting(&user_code, at(1002)).unwrap().map(|device| device.name), Some(name()));
        assert!(logins.decide(&user_code, true, at(1003)).unwrap());
        assert!(matches!(logins.poll(&device_code, at(1004)).unwrap(), PollOutcome::Approved(_)));
        assert!(matches!(logins.poll(&device_code, at(1005)).unwrap(), PollOutcome::Expired));
    }

    #[test]
    fn denied_and_expired_requests_give_no_token() {
        let logins = DeviceLogins::new();
        let (denied, denied_code) = logins.start(name(), source(1), at(1000)).unwrap();
        let (expired, expired_code) = logins.start(name(), source(1), at(1000)).unwrap();

        assert!(logins.decide(&denied_code, false, at(1001)).unwrap());
        assert!(matches!(logins.poll(&denied, at(1002)).unwrap(), PollOutcome::Denied));

        let late = at(1000 + REQUEST_SECONDS);
        assert!(!logins.decide(&expired_code, true, late).unwrap());
        assert!(matches!(logins.poll(&expired, late).unwrap(), PollOutcome::Expired));
    }

    #[test]
    fn a_decided_request_cannot_be_decided_again() {
        let logins = DeviceLogins::new();
        let (_, user_code) = logins.start(name(), source(1), at(1000)).unwrap();

        assert!(logins.decide(&user_code, false, at(1001)).unwrap());
        assert!(!logins.decide(&user_code, true, at(1002)).unwrap());
    }

    #[test]
    fn one_network_cannot_take_every_slot() {
        let logins = DeviceLogins::new();
        for _ in 0..MAX_PENDING_PER_SOURCE {
            logins.start(name(), source(1), at(1000)).unwrap();
        }

        assert!(matches!(logins.start(name(), source(1), at(1001)), Err(DeviceLoginError::TooManyRequests)));
        assert!(logins.start(name(), source(2), at(1001)).is_ok());
        assert!(logins.start(name(), source(1), at(1000 + REQUEST_SECONDS)).is_ok());
    }

    #[test]
    fn ipv6_hosts_are_grouped_by_their_64() {
        let host = |last: u16| Source::of(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0, 0, 0, last)));
        let mapped = Source::of(IpAddr::V6(Ipv4Addr::new(192, 0, 2, 1).to_ipv6_mapped()));

        assert_eq!(host(1), host(2));
        assert_eq!(mapped, Source::of(source(1)));
    }

    #[test]
    fn pending_requests_are_bounded_in_all() {
        let logins = DeviceLogins::new();
        for index in 0..MAX_PENDING {
            logins.start(name(), source(index as u8), at(1000)).unwrap();
        }

        assert!(matches!(logins.start(name(), source(255), at(1001)), Err(DeviceLoginError::TooManyRequests)));
    }

    #[test]
    fn parses_user_codes() {
        let inputs = ["BCDF-GHJK", "bcdfghjk", " bcdf-ghjk ", "BCDF-GHJ", "BCDF-GHJ0", "AAAA-AAAA", ""];

        let results: Vec<String> =
            inputs.iter().map(|input| format!("{input:?} -> {:?}", UserCode::parse(input).as_ref().map(UserCode::as_str))).collect();

        insta::assert_snapshot!(results.join("\n"));
    }
}
