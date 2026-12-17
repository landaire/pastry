//! The image that chat and social sites show in a link preview of a paste.

use std::fmt::Write;
use std::sync::Arc;

use resvg::tiny_skia::Pixmap;
use resvg::tiny_skia::Transform;
use resvg::usvg;
use resvg::usvg::fontdb;
use syntect::highlighting::Color;

use crate::error::CardError;

/// The only font on a card, embedded so that cards look the same on any
/// server.
const FONT: &[u8] = include_bytes!("assets/fonts/DejaVuSansMono.ttf");
const FONT_FAMILY: &str = "DejaVu Sans Mono";

/// The size that Open Graph and Twitter cards use.
pub const WIDTH: u32 = 1200;
pub const HEIGHT: u32 = 630;

/// Most lines of text that fit on a card.
pub const MAX_LINES: usize = 13;

/// Text in one color.
pub struct Run {
    pub color: Color,
    pub text: String,
}

pub struct Card {
    /// The paste's title or the file's path.
    pub heading: String,

    /// The first lines of a text file. Empty for other files.
    pub lines: Vec<Vec<Run>>,

    /// Facts about the file, such as its language and size.
    pub footer: String,
}

/// Draws cards as PNG images.
pub struct CardRenderer {
    options: usvg::Options<'static>,
}

impl CardRenderer {
    pub fn new() -> Self {
        let mut fonts = fontdb::Database::new();
        fonts.load_font_data(FONT.to_vec());
        let options = usvg::Options { font_family: FONT_FAMILY.to_owned(), fontdb: Arc::new(fonts), ..usvg::Options::default() };

        Self { options }
    }

    pub fn render(&self, card: &Card) -> Result<Vec<u8>, CardError> {
        let tree = usvg::Tree::from_str(&card_svg(card), &self.options)?;
        let mut pixmap = Pixmap::new(WIDTH, HEIGHT).ok_or(CardError::Canvas)?;
        resvg::render(&tree, Transform::default(), &mut pixmap.as_mut());

        Ok(pixmap.encode_png()?)
    }
}

/// The card as SVG, on the site's colors: a dark page, the green name, and
/// muted details.
fn card_svg(card: &Card) -> String {
    const MARGIN: u32 = 56;
    const HEADING_SIZE: u32 = 26;
    const CODE_SIZE: u32 = 22;
    const FACTS_SIZE: u32 = 30;
    const LINE_HEIGHT: u32 = 32;
    const FIRST_LINE: u32 = 164;

    let columns = |font_size: u32| -> usize {
        // DejaVu Sans Mono advances 0.602 em per character.
        ((WIDTH - 2 * MARGIN) as f32 / (font_size as f32 * 0.602)) as usize
    };

    let mut svg = String::new();
    let _ = write!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" font-family="{FONT_FAMILY}">"##
    );
    let _ = write!(svg, r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="#171717"/>"##);

    let heading = escape(&cut(&card.heading, columns(HEADING_SIZE) - "pastry  ".len()));
    let _ = write!(
        svg,
        r##"<text x="{MARGIN}" y="92" font-size="{HEADING_SIZE}" xml:space="preserve"><tspan fill="#4ade80">pastry</tspan><tspan fill="#f5f5f5">  {heading}</tspan></text>"##
    );
    let _ = write!(svg, r##"<rect x="{MARGIN}" y="118" width="{}" height="2" fill="#404040"/>"##, WIDTH - 2 * MARGIN);

    // A file that is not text shows its facts large, in place of lines.
    if card.lines.is_empty() {
        let facts = escape(&cut(&card.footer, columns(FACTS_SIZE)));
        let _ = write!(svg, r##"<text x="{MARGIN}" y="340" font-size="{FACTS_SIZE}" fill="#a3a3a3">{facts}</text>"##);
    } else {
        for (index, line) in card.lines.iter().take(MAX_LINES).enumerate() {
            let y = FIRST_LINE + index as u32 * LINE_HEIGHT;
            let _ = write!(svg, r##"<text x="{MARGIN}" y="{y}" font-size="{CODE_SIZE}" xml:space="preserve">"##);
            for run in fit_line(line, columns(CODE_SIZE)) {
                let Color { r, g, b, .. } = run.color;
                let _ = write!(svg, r##"<tspan fill="#{r:02x}{g:02x}{b:02x}">{}</tspan>"##, escape(&run.text));
            }
            svg.push_str("</text>");
        }

        let footer = escape(&cut(&card.footer, columns(20)));
        let _ = write!(svg, r##"<text x="{MARGIN}" y="598" font-size="20" fill="#737373">{footer}</text>"##);
    }

    svg.push_str("</svg>");

    svg
}

/// The runs of a line with tabs expanded and control characters removed,
/// cut to `columns`.
fn fit_line(line: &[Run], columns: usize) -> Vec<Run> {
    const TAB_WIDTH: usize = 4;

    let mut fitted = Vec::new();
    let mut column = 0;
    for run in line {
        let mut text = String::new();
        for character in run.text.chars() {
            if column == columns {
                break;
            }
            if character == '\t' {
                let spaces = (TAB_WIDTH - column % TAB_WIDTH).min(columns - column);
                text.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            } else if !character.is_control() {
                text.push(character);
                column += 1;
            }
        }
        fitted.push(Run { color: run.color, text });
    }

    fitted
}

/// `text` without control characters, cut to `columns` with `...` when longer.
fn cut(text: &str, columns: usize) -> String {
    let characters: Vec<char> = text.chars().filter(|character| !character.is_control()).collect();
    if characters.len() <= columns {
        return characters.into_iter().collect();
    }

    let mut cut: String = characters[..columns.saturating_sub(3)].iter().collect();
    cut.push_str("...");

    cut
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_lines_to_the_card() {
        let white = Color::WHITE;
        let run = |text: &str| Run { color: white, text: text.to_owned() };
        let lines = [vec![run("\tlet x = 1;")], vec![run("ab\tc")], vec![run("0123456789"), run("abcdef")], vec![run("bell\u{7}ring")]];

        let fitted: Vec<String> = lines
            .iter()
            .map(|line| fit_line(line, 12).into_iter().map(|run| format!("[{}]", run.text)).collect::<String>())
            .collect();

        insta::assert_snapshot!(format!("{}\n{}", fitted.join("\n"), cut("a heading that is too long", 12)));
    }

    #[test]
    fn renders_markup_characters_as_text() {
        let line = vec![Run { color: Color::WHITE, text: r#"if a < b && c > "d" { 'e' }"#.to_owned() }];
        let card = Card { heading: "<script>&amp;".to_owned(), lines: vec![line], footer: "rust, 1 B".to_owned() };

        let png = CardRenderer::new().render(&card).unwrap();

        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((frame.width, frame.height), (WIDTH, HEIGHT));
        // The text was drawn with the embedded font, so the first line is
        // not all background.
        let row = |y: u32| &pixels[(y * WIDTH * 4) as usize..((y + 1) * WIDTH * 4) as usize];
        assert!((150..170).any(|y| row(y).chunks(4).any(|pixel| pixel[..3] != [0x17, 0x17, 0x17])));
    }
}
