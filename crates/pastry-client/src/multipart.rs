use std::collections::VecDeque;
use std::io;
use std::io::Cursor;
use std::io::Read;

/// Assembles a `multipart/form-data` body. File contents are read only as
/// the body is sent, so a large file is never held in memory.
pub struct MultipartBuilder {
    boundary: String,
    segments: VecDeque<Segment>,
}

impl MultipartBuilder {
    pub fn new(boundary: String) -> Self {
        Self { boundary, segments: VecDeque::new() }
    }

    pub fn content_type(&self) -> String {
        format!("multipart/form-data; boundary={}", self.boundary)
    }

    pub fn text(&mut self, name: &str, value: &str) {
        let boundary = &self.boundary;
        let name = quote(name);
        let part = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n");

        self.segments.push_back(Segment::Bytes(Cursor::new(part.into_bytes())));
    }

    pub fn file(&mut self, name: &str, file_name: Option<&str>, content: Box<dyn Read>) {
        let boundary = &self.boundary;
        let name = quote(name);
        let disposition = match file_name {
            Some(file_name) => format!("form-data; name=\"{name}\"; filename=\"{}\"", quote(file_name)),
            None => format!("form-data; name=\"{name}\""),
        };
        let header = format!("--{boundary}\r\nContent-Disposition: {disposition}\r\nContent-Type: application/octet-stream\r\n\r\n");

        self.segments.push_back(Segment::Bytes(Cursor::new(header.into_bytes())));
        self.segments.push_back(Segment::Reader(content));
        self.segments.push_back(Segment::Bytes(Cursor::new(b"\r\n".to_vec())));
    }

    pub fn finish(mut self) -> MultipartBody {
        let trailer = format!("--{}--\r\n", self.boundary);
        self.segments.push_back(Segment::Bytes(Cursor::new(trailer.into_bytes())));

        MultipartBody { segments: self.segments }
    }
}

pub struct MultipartBody {
    segments: VecDeque<Segment>,
}

impl Read for MultipartBody {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while let Some(segment) = self.segments.front_mut() {
            let count = match segment {
                Segment::Bytes(bytes) => bytes.read(buf)?,
                Segment::Reader(reader) => reader.read(buf)?,
            };
            if count > 0 || buf.is_empty() {
                return Ok(count);
            }

            self.segments.pop_front();
        }

        Ok(0)
    }
}

enum Segment {
    Bytes(Cursor<Vec<u8>>),
    Reader(Box<dyn Read>),
}

/// Escapes a header parameter the way browsers do in form submissions.
fn quote(value: &str) -> String {
    value.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_fields_and_files() {
        let mut builder = MultipartBuilder::new("BOUNDARY".to_owned());
        builder.text("visibility", "public");
        builder.file("file", Some("main \"1\".rs"), Box::new(Cursor::new(b"fn main() {}\n".to_vec())));
        builder.file("file", None, Box::new(Cursor::new(b"standard input".to_vec())));

        let mut body = String::new();
        builder.finish().read_to_string(&mut body).unwrap();

        insta::assert_snapshot!(body.replace("\r\n", "<CRLF>\n"));
    }
}
