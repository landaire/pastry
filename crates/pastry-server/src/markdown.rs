use std::collections::HashMap;
use std::collections::HashSet;

use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::CowStr;
use pulldown_cmark::Event;
use pulldown_cmark::HeadingLevel;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;

use crate::highlight::Highlighter;
use crate::highlight::escape;

/// A Markdown document rendered to HTML.
pub struct Document {
    pub html: String,

    /// Headings that have text, in document order.
    pub outline: Vec<Heading>,
}

#[derive(Debug)]
pub struct Heading {
    pub level: HeadingLevel,
    pub text: String,
    pub anchor: Anchor,
}

/// Element ID of a heading, unique in its document. It is the lowercase
/// heading text with spaces turned into `-` and characters other than
/// letters, digits, `-`, and `_` removed. GitHub makes heading IDs the same
/// way, so links that a document makes to its own sections work.
#[derive(Debug)]
pub struct Anchor(String);

impl Anchor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A heading whose end has not been read yet.
struct OpenHeading<'a> {
    /// Index of the two events that become its start tag and its link.
    start: usize,
    classes: Vec<CowStr<'a>>,
    attrs: Vec<(CowStr<'a>, Option<CowStr<'a>>)>,
    text: String,
}

/// Renders Markdown to HTML. Raw HTML in the document is shown as text,
/// links may only use web and mail schemes, and fenced code is highlighted.
/// Each heading gets an ID and a link to itself.
pub fn render(text: &str, highlighter: &Highlighter) -> Document {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;

    let mut events = Vec::new();
    let mut outline = Vec::new();
    let mut anchors = Anchors::default();
    let mut heading: Option<OpenHeading<'_>> = None;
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
            Event::Start(Tag::Heading { level: _, id: _, classes, attrs }) => {
                // Both events are replaced when the heading ends and its anchor is known.
                heading = Some(OpenHeading { start: events.len(), classes, attrs, text: String::new() });
                events.extend([Event::Html(CowStr::Borrowed("")), Event::Html(CowStr::Borrowed(""))]);
                continue;
            }
            Event::End(TagEnd::Heading(level)) => {
                if let Some(OpenHeading { start, classes, attrs, text }) = heading.take() {
                    let text = text.trim().to_owned();
                    let anchor = anchors.add(&text);
                    events[start] = Event::Start(Tag::Heading { level, id: Some(anchor.0.clone().into()), classes, attrs });
                    // XSS-SAFETY: anchors hold only letters, digits, `-`, and `_`.
                    let link = format!(r##"<a class="heading-link" href="#{}" aria-label="link to this section"></a>"##, anchor.as_str());
                    events[start + 1] = Event::Html(link.into());
                    if !text.is_empty() {
                        outline.push(Heading { level, text, anchor });
                    }
                }
                Event::End(TagEnd::Heading(level))
            }
            Event::FootnoteReference(label) => Event::FootnoteReference(footnote_id(&label)),
            Event::Start(Tag::FootnoteDefinition(label)) => Event::Start(Tag::FootnoteDefinition(footnote_id(&label))),
            Event::Html(html) | Event::InlineHtml(html) => Event::Text(html),
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                Event::Start(Tag::Link { link_type, dest_url: safe_url(dest_url, &["http", "https", "mailto"]), title, id })
            }
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                Event::Start(Tag::Image { link_type, dest_url: safe_url(dest_url, &["http", "https"]), title, id })
            }
            other => other,
        };

        if let Some(open) = &mut heading {
            match &event {
                Event::Text(text) | Event::Code(text) => open.text.push_str(text),
                Event::SoftBreak | Event::HardBreak => open.text.push(' '),
                _ => {}
            }
        }
        events.push(event);
    }

    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());

    Document { html, outline }
}

/// Heading anchors given out in one document.
#[derive(Default)]
struct Anchors {
    used: HashSet<String>,

    /// Next suffix to try for each base ID, so that many equal headings take
    /// linear time.
    next_suffix: HashMap<String, usize>,
}

impl Anchors {
    /// A new anchor for a heading with `text`. A repeated ID gets a numbered
    /// suffix.
    fn add(&mut self, text: &str) -> Anchor {
        let mut base: String = text
            .chars()
            .flat_map(char::to_lowercase)
            .filter_map(|character| match character {
                ' ' => Some('-'),
                '-' | '_' => Some(character),
                _ if character.is_alphanumeric() => Some(character),
                _ => None,
            })
            .collect();
        if base.is_empty() {
            base.push_str("section");
        }

        let mut anchor = base.clone();
        let mut suffix = self.next_suffix.get(&base).copied().unwrap_or(1);
        while self.used.contains(&anchor) {
            anchor = format!("{base}-{suffix}");
            suffix += 1;
        }
        self.next_suffix.insert(base, suffix);
        self.used.insert(anchor.clone());

        Anchor(anchor)
    }
}

/// Element ID of a footnote. The `fn:` prefix keeps it apart from heading
/// anchors, which cannot hold `:`.
fn footnote_id(label: &str) -> CowStr<'static> {
    format!("fn:{label}").into()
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

        insta::assert_snapshot!(render(document, &highlighter).html);
    }

    #[test]
    fn outlines_headings() {
        let highlighter = Highlighter::new().unwrap();
        let document = "\
# Getting started

## Install `pastry`

## Install `pastry`

## install-pastry-1

### *Emphasis*, a [link](https://example.com), and <b>html</b>

#### Unicode 2 Text

#

## !!!

Setext
heading
-------

## Note

Text with a footnote[^note].

[^note]: The footnote.
";

        let rendered = render(document, &highlighter);
        insta::assert_snapshot!(format!("{}\n{:#?}", rendered.html, rendered.outline));
    }
}
