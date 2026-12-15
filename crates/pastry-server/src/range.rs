use std::ops::Range;

/// What a `Range` request header asks of a file of `len` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RangeRequest {
    /// No header, a header this server does not serve (several ranges or
    /// another unit), or a malformed one: the whole file is sent.
    Whole,

    /// One satisfiable range, sent as a partial response.
    Partial(Range<u64>),

    /// A range that lies outside the file.
    Unsatisfiable,
}

impl RangeRequest {
    pub fn parse(header: Option<&str>, len: u64) -> Self {
        let Some(spec) = header.and_then(|header| header.trim().strip_prefix("bytes=")) else {
            return Self::Whole;
        };
        if spec.contains(',') {
            return Self::Whole;
        }
        let Some((start, end)) = spec.trim().split_once('-') else {
            return Self::Whole;
        };

        let (start, end) = (start.trim(), end.trim());
        let range = match (start.is_empty(), end.is_empty()) {
            // `bytes=-N`: the last N bytes.
            (true, false) => {
                let Ok(suffix) = end.parse::<u64>() else {
                    return Self::Whole;
                };
                if suffix == 0 {
                    return Self::Unsatisfiable;
                }
                len.saturating_sub(suffix)..len
            }
            // `bytes=N-`: from N to the end.
            (false, true) => {
                let Ok(first) = start.parse::<u64>() else {
                    return Self::Whole;
                };
                first..len
            }
            // `bytes=N-M`: N through M inclusive.
            (false, false) => {
                let (Ok(first), Ok(last)) = (start.parse::<u64>(), end.parse::<u64>()) else {
                    return Self::Whole;
                };
                if last < first {
                    return Self::Whole;
                }
                first..last.saturating_add(1).min(len)
            }
            (true, true) => return Self::Whole,
        };

        if range.start >= len {
            return Self::Unsatisfiable;
        }

        Self::Partial(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_range_headers() {
        let cases = [
            None,
            Some("bytes=0-99"),
            Some("bytes=100-"),
            Some("bytes=-10"),
            Some("bytes=-5000"),
            Some("bytes=990-5000"),
            Some("bytes=1000-"),
            Some("bytes=5-4"),
            Some("bytes=0-1,5-6"),
            Some("items=0-1"),
            Some("bytes=-0"),
            Some("bytes=x-1"),
            Some("bytes=-"),
        ];

        let results: Vec<String> =
            cases.iter().map(|header| format!("{header:?} -> {:?}", RangeRequest::parse(*header, 1000))).collect();

        insta::assert_snapshot!(results.join("\n"));
    }
}
