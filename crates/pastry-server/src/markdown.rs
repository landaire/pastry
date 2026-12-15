use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::CowStr;
use pulldown_cmark::Event;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;

use crate::highlight::Highlighter;
use crate::highlight::escape;

/// Renders Markdown to HTML. Raw HTML in the document is shown as text,
/// links may only use web and mail schemes, and fenced code is highlighted.
pub fn render(text: &str, highlighter: &Highlighter) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;

    let mut events = Vec::new();
    let mut code_block: Option<(String, String)> = None;
    for event in Parser::new_ext(text, options) {
        if let Some((info, code)) = &mut code_block {
            match event {
                Event::Text(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let html = code_block_html(highlighter, info, code);
                    events.push(Event::Html(html.into()));
                    code_block = None;
                }
                _ => {
                    // Code blocks hold only text.
                }
            }
            continue;
        }

        let event = match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or_default().to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                code_block = Some((info, String::new()));
                continue;
            }
            Event::Html(html) | Event::InlineHtml(html) => Event::Text(html),
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                Event::Start(Tag::Link { link_type, dest_url: safe_url(dest_url, &["http", "https", "mailto"]), title, id })
            }
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                Event::Start(Tag::Image { link_type, dest_url: safe_url(dest_url, &["http", "https"]), title, id })
            }
            other => other,
        };
        events.push(event);
    }

    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());

    html
}

fn code_block_html(highlighter: &Highlighter, info: &str, code: &str) -> String {
    let language = (!info.is_empty()).then(|| highlighter.resolve(info)).flatten();
    let body = match highlighter.highlight(language.as_ref(), code) {
        Ok(html) => html,
        Err(error) => {
            tracing::warn!(%error, info, "could not highlight a Markdown code block");
            escape(code)
        }
    };

    format!("<pre><code>{body}</code></pre>")
}

/// `url` when it is relative or uses one of `schemes`, otherwise an empty link.
fn safe_url<'a>(url: CowStr<'a>, schemes: &[&str]) -> CowStr<'a> {
    let scheme_end = url.find(|character: char| matches!(character, ':' | '/' | '?' | '#'));
    let scheme = match scheme_end {
        Some(end) if url[end..].starts_with(':') => Some(&url[..end]),
        _ => None,
    };

    match scheme {
        Some(scheme) if !schemes.iter().any(|allowed| allowed.eq_ignore_ascii_case(scheme.trim())) => CowStr::Borrowed(""),
        _ => url,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_documents_safely() {
        let highlighter = Highlighter::new().unwrap();
        let document = "\
# Title

Some *emphasis* and a [link](https://example.com) and [bad](javascript:alert(1)) and [Bad](JaVaScRiPt:alert(1)).

<script>alert(1)</script>

Inline <b>html</b> and ![image](data:image/png;base64,AAAA) and ![ok](https://example.com/a.png) and [relative](other#part).

| a | b |
|---|---|
| 1 | 2 |

- [x] done

```rust
let x = 1;
```

```unknown-language
<raw>
```
";

        insta::assert_snapshot!(render(document, &highlighter));
    }
}
