use std::collections::HashMap;
use std::collections::HashSet;
use std::panic;

use mermaid_rs_renderer::LayoutConfig;
use mermaid_rs_renderer::Theme;
use percent_encoding::AsciiSet;
use percent_encoding::CONTROLS;
use percent_encoding::utf8_percent_encode;
use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::CowStr;
use pulldown_cmark::Event;
use pulldown_cmark::HeadingLevel;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;

use crate::error::DiagramError;
use crate::highlight::Highlighter;
use crate::highlight::escape;

/// Characters escaped in the `data:` address of a drawn diagram. `%` and `#`
/// would change the data, the URL parser drops tabs and newlines, and `"` and
/// `&` would end or change the HTML attribute.
const DIAGRAM_URL: &AsciiSet = &CONTROLS.add(b'%').add(b'#').add(b'"').add(b'&');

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
/// links may only use web and mail schemes, fenced code is highlighted, and
/// Mermaid diagrams are drawn as images. Each heading gets an ID and a link
/// to itself.
pub fn render(text: &str, highlighter: &Highlighter) -> Document {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;

    let mut events = Vec::new();
    let mut outline = Vec::new();
    let mut anchors = Anchors::default();
    let mut diagrams = DiagramBudget::new();
    let mut heading: Option<OpenHeading<'_>> = None;
    let mut code_block: Option<(String, String)> = None;
    for event in Parser::new_ext(text, options) {
        if let Some((info, code)) = &mut code_block {
            match event {
                Event::Text(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let html = if info.eq_ignore_ascii_case("mermaid") {
                        diagram_html(highlighter, code, &mut diagrams)
                    } else {
                        code_block_html(highlighter, info, code)
                    };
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

/// What is left of the diagram drawing allowed for one document. A page load
/// waits for every diagram on the page. Laying out nodes and edges takes time
/// that grows faster than their number, and the size of the source bounds
/// the work for kinds of diagram without them, such as Git graphs.
struct DiagramBudget {
    diagrams: usize,
    elements: usize,
    image_bytes: usize,
}

impl DiagramBudget {
    const MAX_DIAGRAMS: usize = 20;
    const MAX_DIAGRAM_BYTES: usize = 16 * 1024;
    const MAX_DIAGRAM_ELEMENTS: usize = 150;
    const MAX_DOCUMENT_ELEMENTS: usize = 450;
    const MAX_DOCUMENT_IMAGE_BYTES: usize = 4 * 1024 * 1024;

    fn new() -> Self {
        Self { diagrams: Self::MAX_DIAGRAMS, elements: Self::MAX_DOCUMENT_ELEMENTS, image_bytes: Self::MAX_DOCUMENT_IMAGE_BYTES }
    }
}

/// A Mermaid diagram drawn as an image, or its source with the reason it
/// could not be drawn.
fn diagram_html(highlighter: &Highlighter, code: &str, budget: &mut DiagramBudget) -> String {
    match draw_diagram(code, budget) {
        // XSS-SAFETY: an SVG image runs no scripts, and the address escapes
        // every character that could end the attribute.
        Ok(svg) => format!(
            r#"<p class="diagram"><img src="data:image/svg+xml,{}" alt="Mermaid diagram"></p>"#,
            utf8_percent_encode(&svg, DIAGRAM_URL)
        ),
        Err(error) => {
            let source = code_block_html(highlighter, "", code);
            format!(r#"{source}<p class="diagram-error">This diagram could not be drawn: {}</p>"#, escape(&error.to_string()))
        }
    }
}

fn draw_diagram(code: &str, budget: &mut DiagramBudget) -> Result<String, DiagramError> {
    budget.diagrams = budget.diagrams.checked_sub(1).ok_or(DiagramError::TooMany { limit: DiagramBudget::MAX_DIAGRAMS })?;
    if code.len() > DiagramBudget::MAX_DIAGRAM_BYTES {
        return Err(DiagramError::TooLarge { limit: DiagramBudget::MAX_DIAGRAM_BYTES });
    }

    // The renderer is young and the input is untrusted. A panic on one diagram
    // shows that diagram as code instead of failing the page.
    let parsed = panic::catch_unwind(|| mermaid_rs_renderer::parse_mermaid_strict(code)).map_err(|_| DiagramError::Panicked)??;
    let elements = parsed.graph.nodes.len() + parsed.graph.edges.len();
    let limit = budget.elements.min(DiagramBudget::MAX_DIAGRAM_ELEMENTS);
    if elements > limit {
        return Err(DiagramError::TooComplex { elements, limit });
    }
    budget.elements -= elements;

    let mut theme = Theme::dark();
    // The page background, which also fills shapes that have no color of their own.
    theme.background = "#171717".to_owned();
    // The reader's browser draws the text, so the fonts on this server are no
    // better a guess at its width than fixed widths, which the renderer uses
    // for ASCII labels.
    let config = LayoutConfig { fast_text_metrics: true, ..LayoutConfig::default() };

    let svg = panic::catch_unwind(|| {
        let layout = mermaid_rs_renderer::compute_layout(&parsed.graph, &theme, &config);
        mermaid_rs_renderer::render_svg(&layout, &theme, &config)
    })
    .map_err(|_| DiagramError::Panicked)?;
    budget.image_bytes = budget.image_bytes.checked_sub(svg.len()).ok_or(DiagramError::ImageTooLarge { limit: budget.image_bytes })?;

    Ok(svg)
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

    #[test]
    fn draws_mermaid_diagrams() {
        let highlighter = Highlighter::new().unwrap();
        let diagram = "flowchart LR\n    A[\"50% & #1\"] --> B{Ready?}\n";
        let document = format!("```mermaid\n{diagram}```\n\n```Mermaid\nnot a diagram\n```\n");

        let html = render(&document, &highlighter).html;
        let prefix = "data:image/svg+xml,";
        let start = html.find(prefix).unwrap() + prefix.len();
        let end = start + html[start..].find('"').unwrap();
        let svg = percent_encoding::percent_decode_str(&html[start..end]).decode_utf8().unwrap();

        assert_eq!(svg, draw_diagram(diagram, &mut DiagramBudget::new()).unwrap());
        insta::assert_snapshot!(format!("{}[svg]{}", &html[..start], &html[end..]));
    }

    #[test]
    fn limits_diagram_drawing() {
        let chain = |edges: usize| -> String {
            let lines: String = (0..edges).map(|index| format!("    n{index} --> n{}\n", index + 1)).collect();
            format!("flowchart LR\n{lines}")
        };

        let mut budget = DiagramBudget::new();
        assert!(matches!(draw_diagram(&chain(75), &mut budget), Err(DiagramError::TooComplex { elements: 151, limit: 150 })));

        // 7 diagrams of 61 nodes and edges leave 23 of the document's 450.
        for _ in 0..7 {
            draw_diagram(&chain(30), &mut budget).unwrap();
        }
        assert!(matches!(draw_diagram(&chain(30), &mut budget), Err(DiagramError::TooComplex { elements: 61, limit: 23 })));

        let mut budget = DiagramBudget::new();
        for _ in 0..20 {
            draw_diagram(&chain(1), &mut budget).unwrap();
        }
        assert!(matches!(draw_diagram(&chain(1), &mut budget), Err(DiagramError::TooMany { limit: 20 })));

        let mut budget = DiagramBudget { image_bytes: 10, ..DiagramBudget::new() };
        assert!(matches!(draw_diagram(&chain(1), &mut budget), Err(DiagramError::ImageTooLarge { limit: 10 })));
    }
}
