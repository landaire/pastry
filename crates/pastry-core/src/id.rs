use std::fmt;
use std::num::NonZeroU64;
use std::str::FromStr;

use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;

use crate::error::ParseIdError;

/// Lowercase RFC 4648 base32. It has no uppercase letters, so a secret never
/// begins with the `P` of a public ID.
const BASE32_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Sequential number of a public paste, written `P<number>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicId(NonZeroU64);

impl PublicId {
    pub const FIRST: Self = Self(NonZeroU64::MIN);

    pub fn new(number: NonZeroU64) -> Self {
        Self(number)
    }

    pub fn number(self) -> NonZeroU64 {
        self.0
    }

    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl fmt::Display for PublicId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "P{}", self.0)
    }
}

/// 160 random bits that name a private paste and encrypt it, written as 32
/// base32 digits. The server derives its lookup key and the encryption keys
/// from the secret and never stores it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PasteSecret([u8; PasteSecret::BYTES]);

impl PasteSecret {
    pub const BYTES: usize = 20;
    pub const ENCODED_LEN: usize = Self::BYTES * 8 / 5;

    pub fn from_bytes(bytes: [u8; Self::BYTES]) -> Self {
        Self(bytes)
    }

    /// Draws a new secret from the operating system's random number generator.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; Self::BYTES];
        getrandom::fill(&mut bytes)?;

        Ok(Self(bytes))
    }

    pub fn bytes(&self) -> [u8; Self::BYTES] {
        self.0
    }

    fn parse(text: &str) -> Result<Self, ParseIdError> {
        let digit_value = |character: char| BASE32_ALPHABET.iter().position(|&digit| char::from(digit) == character);

        if let Some(character) = text.chars().find(|&character| digit_value(character).is_none()) {
            return Err(ParseIdError::PrivateCharacter { character });
        }

        if text.len() != Self::ENCODED_LEN {
            return Err(ParseIdError::PrivateLength { length: text.len(), expected: Self::ENCODED_LEN });
        }

        let mut bytes = [0; Self::BYTES];
        for (group, digits) in bytes.chunks_exact_mut(5).zip(text.as_bytes().chunks_exact(8)) {
            let bits = digits
                .iter()
                .filter_map(|&digit| digit_value(char::from(digit)))
                .fold(0u64, |bits, value| (bits << 5) | value as u64);
            group.copy_from_slice(&bits.to_be_bytes()[3..]);
        }

        Ok(Self(bytes))
    }
}

impl fmt::Display for PasteSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for group in self.0.chunks_exact(5) {
            let mut padded = [0; 8];
            padded[3..].copy_from_slice(group);
            let bits = u64::from_be_bytes(padded);
            for shift in (0..8).rev() {
                let digit = BASE32_ALPHABET[((bits >> (shift * 5)) & 0x1f) as usize];
                write!(f, "{}", char::from(digit))?;
            }
        }

        Ok(())
    }
}

impl fmt::Debug for PasteSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasteSecret(..)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PasteId {
    Public(PublicId),
    Private(PasteSecret),
}

impl PasteId {
    pub fn is_public(self) -> bool {
        matches!(self, Self::Public(_))
    }
}

impl fmt::Display for PasteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public(id) => id.fmt(f),
            Self::Private(id) => id.fmt(f),
        }
    }
}

impl FromStr for PasteId {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let Some(digits) = text.strip_prefix('P') else {
            return PasteSecret::parse(text).map(Self::Private);
        };

        let well_formed = !digits.is_empty() && !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit());
        if !well_formed {
            return Err(ParseIdError::PublicNumber);
        }

        let number = digits.parse::<NonZeroU64>().map_err(|_| ParseIdError::PublicNumber)?;

        Ok(Self::Public(PublicId(number)))
    }
}

impl Serialize for PasteId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PasteId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = <&str>::deserialize(deserializer)?;

        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_round_trip() {
        let samples = [[0u8; PasteSecret::BYTES], [0xff; PasteSecret::BYTES], *b"\x01\x23\x45\x67\x89\xab\xcd\xef\x10\x32\x54\x76\x98\xba\xdc\xfe\x00\x11\x22\x33"];

        for bytes in samples {
            let id = PasteId::Private(PasteSecret::from_bytes(bytes));
            let text = id.to_string();

            assert_eq!(text.len(), PasteSecret::ENCODED_LEN);
            assert_eq!(text.parse::<PasteId>(), Ok(id));
        }
    }

    #[test]
    fn parses_identifiers() {
        let inputs = [
            "P1",
            "P42",
            "P18446744073709551615",
            "P18446744073709551616",
            "P0",
            "P007",
            "P",
            "P-1",
            "p1",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "aebagbafaydqqcikbmga2dqpaebagbaf",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaA",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\u{e9}",
            "",
        ];

        let results: Vec<String> = inputs
            .iter()
            .map(|input| match input.parse::<PasteId>() {
                Ok(id) => format!("{input:?} -> {id:?} displayed as {id}"),
                Err(error) => format!("{input:?} -> error: {error}"),
            })
            .collect();

        insta::assert_snapshot!(results.join("\n"));
    }

    #[test]
    fn serializes_as_a_string() {
        let id = PasteId::Public(PublicId::new(NonZeroU64::new(7).unwrap()));

        assert_eq!(serde_json::to_string(&id).unwrap(), "\"P7\"");
        assert_eq!(serde_json::from_str::<PasteId>("\"P7\"").unwrap(), id);
    }
}
