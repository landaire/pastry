use std::fmt;

use jiff::Timestamp;
use pastry_core::LinkPreview;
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

    /// Pastes made before the setting existed show previews, as new ones do
    /// unless the uploader hides them.
    #[serde(default)]
    pub preview: LinkPreview,

    pub files: Vec<FileRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileRecord {
    /// Directory that holds the file. `None` puts it at the top of the paste.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<Directory>,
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
        let cleaned = clean_component(base)?;

        Some(Self(truncate(&cleaned, MAX_BYTES).to_owned()))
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

/// Directory of a file within a paste, such as `src/bin`: names without
/// control characters, separated by `/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Directory(String);

impl Directory {
    /// The directories of an uploaded file's path: every name before its last
    /// `/` or `\`. Empty, `.`, and `..` names are dropped, since the path only
    /// places the file in the paste's tree.
    pub fn parse(path: &str) -> Option<Self> {
        // The file tree has a line for each directory, so the depth bounds
        // its size along with the number of files.
        const MAX_DEPTH: usize = 32;
        const MAX_BYTES: usize = 1024;
        const MAX_NAME_BYTES: usize = 255;

        let (directories, _) = path.rsplit_once(['/', '\\'])?;

        // Names past a limit are dropped whole rather than cut.
        let mut directory = String::new();
        for name in directories.split(['/', '\\']).filter_map(clean_component).take(MAX_DEPTH) {
            let name = truncate(&name, MAX_NAME_BYTES);
            let separator = usize::from(!directory.is_empty());
            if directory.len() + separator + name.len() > MAX_BYTES {
                break;
            }
            if separator == 1 {
                directory.push('/');
            }
            directory.push_str(name);
        }

        (!directory.is_empty()).then_some(Self(directory))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Names of the directories from the top of the paste down.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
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

/// One name of a path without control characters or surrounding spaces.
/// `None` for a name that is empty, `.`, or `..`.
fn clean_component(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|character| !character.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }

    Some(trimmed.to_owned())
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
    fn parses_directories() {
        let inputs = ["main.rs", "src/lib.rs", "src/bin/main.rs", "C:\\Users\\a\\notes.txt", "./a/../b//c/ d /x", "dir/", "/abs/x"];

        let results: Vec<String> = inputs.iter().map(|input| format!("{input:?} -> {:?}", Directory::parse(input))).collect();

        insta::assert_snapshot!(results.join("\n"));
    }

    #[test]
    fn limits_directory_length() {
        let path = format!("{}/file", vec!["a".repeat(300); 5].join("/"));

        let lengths: Vec<usize> = Directory::parse(&path).unwrap().names().map(str::len).collect();

        // Each name is cut to 255 bytes, and the fifth would pass 1024 in all.
        assert_eq!(lengths, [255, 255, 255, 255]);

        let deep = format!("{}/file", vec!["d"; 40].join("/"));
        assert_eq!(Directory::parse(&deep).unwrap().names().count(), 32);
    }

    #[test]
    fn formats_sizes() {
        let sizes = [0, 1023, 1024, 1536, 10 * 1024 * 1024, 5 * 1024 * 1024 * 1024];

        let results: Vec<String> = sizes.iter().map(|&bytes| format!("{bytes} -> {}", ByteSize::new(bytes))).collect();

        insta::assert_snapshot!(results.join("\n"));
    }
}
