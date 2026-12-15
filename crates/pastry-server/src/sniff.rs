use crate::paste::FileName;
use crate::paste::MediaType;

/// Examines a file as it streams in: keeps its first bytes for type
/// detection and checks whether the whole file is UTF-8 text.
pub struct ContentSniffer {
    head: Vec<u8>,
    is_text: bool,

    /// Start of a UTF-8 sequence that the previous chunk cut off.
    pending: Vec<u8>,
}

impl ContentSniffer {
    /// Bytes kept for type and language detection.
    pub const HEAD_BYTES: usize = 64 * 1024;

    pub fn new() -> Self {
        Self { head: Vec::new(), is_text: true, pending: Vec::new() }
    }

    pub fn update(&mut self, mut chunk: &[u8]) {
        let wanted = Self::HEAD_BYTES.saturating_sub(self.head.len()).min(chunk.len());
        self.head.extend_from_slice(&chunk[..wanted]);

        if !self.is_text {
            return;
        }

        // A NUL byte is valid UTF-8 but marks the file as binary.
        if chunk.contains(&0) {
            self.is_text = false;
            return;
        }

        while !self.pending.is_empty() {
            let Some((&byte, rest)) = chunk.split_first() else {
                return;
            };
            self.pending.push(byte);
            chunk = rest;

            match std::str::from_utf8(&self.pending) {
                Ok(_) => self.pending.clear(),
                Err(error) if error.error_len().is_some() => {
                    self.is_text = false;
                    return;
                }
                Err(_) => {
                    // The sequence is still incomplete.
                }
            }
        }

        if let Err(error) = std::str::from_utf8(chunk) {
            match error.error_len() {
                Some(_) => self.is_text = false,
                None => self.pending.extend_from_slice(&chunk[error.valid_up_to()..]),
            }
        }
    }

    pub fn finish(self) -> Sniffed {
        Sniffed { is_text: self.is_text && self.pending.is_empty(), head: self.head }
    }
}

impl Default for ContentSniffer {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Sniffed {
    head: Vec<u8>,
    is_text: bool,
}

impl Sniffed {
    pub fn is_text(&self) -> bool {
        self.is_text
    }

    /// The UTF-8 text at the start of a text file. The cut at
    /// [`ContentSniffer::HEAD_BYTES`] may fall inside a character, which is dropped.
    pub fn text_head(&self) -> Option<&str> {
        if !self.is_text {
            return None;
        }

        let valid = match std::str::from_utf8(&self.head) {
            Ok(text) => text,
            Err(error) => std::str::from_utf8(&self.head[..error.valid_up_to()]).ok()?,
        };

        Some(valid)
    }

    /// Text files are `text/plain`. Other files are identified by their
    /// leading bytes, then by their file name's extension.
    pub fn media_type(&self, name: Option<&FileName>) -> MediaType {
        if self.is_text {
            return MediaType::new(MediaType::TEXT);
        }

        if let Some(kind) = infer::get(&self.head) {
            return MediaType::new(kind.mime_type());
        }

        let guessed = name.and_then(|name| mime_guess::from_path(name.as_str()).first());
        match guessed {
            Some(mime) => MediaType::new(mime.essence_str()),
            None => MediaType::new(MediaType::BINARY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sniff_in_chunks(bytes: &[u8], chunk_size: usize) -> Sniffed {
        let mut sniffer = ContentSniffer::new();
        for chunk in bytes.chunks(chunk_size) {
            sniffer.update(chunk);
        }

        sniffer.finish()
    }

    #[test]
    fn multibyte_characters_split_across_chunks_are_text() {
        let text = "caf\u{e9} \u{1f600} \u{4e2d}\u{6587}".repeat(10);

        for chunk_size in 1..8 {
            assert!(sniff_in_chunks(text.as_bytes(), chunk_size).is_text(), "chunk size {chunk_size}");
        }
    }

    #[test]
    fn invalid_or_truncated_utf8_is_binary() {
        let cases: [&[u8]; 4] = [b"abc\xffdef", b"abc\xe2\x82", b"abc\0def", b"\xf0\x9f\x98"];

        for bytes in cases {
            for chunk_size in 1..4 {
                assert!(!sniff_in_chunks(bytes, chunk_size).is_text(), "{bytes:?} in chunks of {chunk_size}");
            }
        }
    }

    #[test]
    fn identifies_media_types() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice();
        let pdf = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".as_slice();
        let cases: [(&[u8], Option<&str>); 6] = [
            (b"fn main() {}\n", Some("main.rs")),
            (b"", None),
            (png, Some("picture.txt")),
            (pdf, None),
            (b"\0\x01\x02", Some("song.mp3")),
            (b"\0\x01\x02", None),
        ];

        let results: Vec<String> = cases
            .iter()
            .map(|(bytes, name)| {
                let name = name.and_then(FileName::parse);
                let sniffed = sniff_in_chunks(bytes, 3);
                format!("{name:?} -> {}", sniffed.media_type(name.as_ref()).as_str())
            })
            .collect();

        insta::assert_snapshot!(results.join("\n"));
    }
}
