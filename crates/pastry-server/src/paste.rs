use std::fmt;

use jiff::Timestamp;
use serde::Deserialize;
use serde::Serialize;

pub struct PasteRecord {
    pub created: Timestamp,
    pub manifest: Manifest,
}

/// Description of a paste's files. It is sealed for a private paste, since
/// names and titles reveal as much as contents.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub title: Option<Title>,
    pub files: Vec<FileRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileRecord {
    pub name: Option<FileName>,
    pub media_type: MediaType,
    /// Size of the plain text.
    pub size: ByteSize,

    pub object: ObjectName,

    /// Syntax used to highlight a text file. `None` shows it as plain text.
    pub language: Option<Language>,
}

impl FileRecord {
    pub fn kind(&self) -> FileKind {
        const INLINE_IMAGES: &[&str] = &[
            "image/avif",
            "image/bmp",
            "image/gif",
            "image/jpeg",
            "image/png",
            "image/vnd.microsoft.icon",
            "image/webp",
            "image/x-icon",
        ];

        let media_type = self.media_type.as_str();
        if self.media_type.is_text() {
            return match &self.language {
                Some(language) if language.is_markdown() => FileKind::Markdown,
                _ => FileKind::Text,
            };
        }

        if INLINE_IMAGES.contains(&media_type) {
            return FileKind::Image;
        }

        if media_type.starts_with("video/") {
            return FileKind::Video;
        }

        if media_type.starts_with("audio/") {
            return FileKind::Audio;
        }

        if media_type == "application/pdf" {
            return FileKind::Pdf;
        }

        FileKind::Binary
    }
}

/// How the web page presents a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Text,
    Markdown,
    Image,
    Video,
    Audio,
    Pdf,
    Binary,
}

/// Base name of an uploaded file, without directories or control characters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileName(String);

impl FileName {
    pub fn parse(raw: &str) -> Option<Self> {
        const MAX_BYTES: usize = 255;

        let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        let cleaned: String = base.chars().filter(|character| !character.is_control()).collect();
        let trimmed = cleaned.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            return None;
        }

        Some(Self(truncate(trimmed, MAX_BYTES).to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn extension(&self) -> Option<&str> {
        let (stem, extension) = self.0.rsplit_once('.')?;

        (!stem.is_empty()).then_some(extension)
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One line of text naming a paste.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Title(String);

impl Title {
    pub fn parse(raw: &str) -> Option<Self> {
        const MAX_BYTES: usize = 200;

        let single_line: String =
            raw.chars().map(|character| if character.is_control() { ' ' } else { character }).collect();
        let trimmed = single_line.trim();
        if trimmed.is_empty() {
            return None;
        }

        Some(Self(truncate(trimmed, MAX_BYTES).to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// MIME essence such as `image/png`. Every UTF-8 text file is `text/plain`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MediaType(String);

impl MediaType {
    pub const TEXT: &str = "text/plain";
    pub const BINARY: &str = "application/octet-stream";

    pub fn new(essence: &str) -> Self {
        Self(essence.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_text(&self) -> bool {
        self.0 == Self::TEXT
    }
}

/// Name of a syntax in the highlighter's syntax set, such as `Rust`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Language(String);

impl Language {
    pub fn new(name: &str) -> Self {
        Self(name.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_markdown(&self) -> bool {
        self.0 == "Markdown"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ByteSize(u64);

impl ByteSize {
    pub fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    pub fn bytes(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ByteSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];

        if self.0 < 1024 {
            return write!(f, "{} B", self.0);
        }

        let mut value = self.0 as f64 / 1024.0;
        let mut unit = UNITS[0];
        for next in &UNITS[1..] {
            if value < 1024.0 {
                break;
            }
            value /= 1024.0;
            unit = next;
        }

        write!(f, "{value:.1} {unit}")
    }
}

/// Random name of the object that holds a file. It is unrelated to the
/// contents, so objects in storage cannot be matched to pastes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectName(String);

impl ObjectName {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)?;

        Ok(Self(bytes.iter().map(|byte| format!("{byte:02x}")).collect()))
    }

    pub fn path(&self) -> object_store::path::Path {
        object_store::path::Path::from_iter(["files", self.0.as_str()])
    }
}

/// Longest prefix of `text` that fits in `max_bytes` without splitting a character.
fn truncate(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }

    let end = (0..=max_bytes).rev().find(|&end| text.is_char_boundary(end)).unwrap_or(0);

    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_names() {
        let long = "x".repeat(300) + ".rs";
        let inputs = ["main.rs", "src/lib.rs", "C:\\Users\\a\\notes.txt", "  spaced  ", "bad\nname\t.md", "..", "dir/", "", long.as_str()];

        let results: Vec<String> = inputs.iter().map(|input| format!("{input:?} -> {:?}", FileName::parse(input))).collect();

        insta::assert_snapshot!(results.join("\n"));
    }

    #[test]
    fn formats_sizes() {
        let sizes = [0, 1023, 1024, 1536, 10 * 1024 * 1024, 5 * 1024 * 1024 * 1024];

        let results: Vec<String> = sizes.iter().map(|&bytes| format!("{bytes} -> {}", ByteSize::new(bytes))).collect();

        insta::assert_snapshot!(results.join("\n"));
    }
}
