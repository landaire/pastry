use std::sync::Arc;

use maud::Html;

use crate::error::ViewError;
use crate::highlight::Highlighter;
use crate::highlight::escape;
use crate::markdown;
use crate::markdown::Heading;
use crate::paste::FileKind;
use crate::store::OpenedPaste;
use crate::store::Store;

/// What the paste page shows for one file.
pub enum FileView {
    Code { html: Html, lines: usize },
    Markdown { html: Html, outline: Vec<Heading> },
    TooLarge,
    Image,
    Video,
    Audio,
    Pdf,
    Binary,
}

/// How a Markdown file is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextMode {
    Rendered,
    Source,
}

pub async fn file_view(
    store: &Store,
    highlighter: Arc<Highlighter>,
    paste: &OpenedPaste,
    index: usize,
    mode: TextMode,
) -> Result<FileView, ViewError> {
    const MAX_DISPLAY_BYTES: u64 = 4 * 1024 * 1024;
    const MAX_HIGHLIGHT_BYTES: u64 = 512 * 1024;

    let file = &paste.record.manifest.files[index];
    let kind = file.kind();
    match kind {
        FileKind::Text | FileKind::Markdown => {}
        FileKind::Image => return Ok(FileView::Image),
        FileKind::Video => return Ok(FileView::Video),
        FileKind::Audio => return Ok(FileView::Audio),
        FileKind::Pdf => return Ok(FileView::Pdf),
        FileKind::Binary => return Ok(FileView::Binary),
    }

    let size = file.size.bytes();
    if size > MAX_DISPLAY_BYTES {
        return Ok(FileView::TooLarge);
    }

    let bytes = store.blobs().read(&file.object, paste.layout(file), paste.sealing(index)).await?;
    let text = String::from_utf8(bytes).map_err(|_| ViewError::Encoding)?;

    let render_markdown = kind == FileKind::Markdown && mode == TextMode::Rendered;
    // Highlighting a large file takes too long for a page load.
    let language = if size <= MAX_HIGHLIGHT_BYTES { file.language.clone() } else { None };

    let view = tokio::task::spawn_blocking(move || {
        if render_markdown {
            let document = markdown::render(&text, &highlighter);
            // XSS-SAFETY: the Markdown renderer escapes raw HTML in the document.
            return FileView::Markdown { html: Html::from_already_escaped(document.html), outline: document.outline };
        }

        let lines = text.lines().count().max(1);
        let html = match highlighter.highlight(language.as_ref(), &text) {
            Ok(html) => html,
            Err(error) => {
                tracing::warn!(%error, "could not highlight a file; showing it as plain text");
                escape(&text)
            }
        };

        // XSS-SAFETY: the highlighter escapes the text between its spans.
        FileView::Code { html: Html::from_already_escaped(html), lines }
    })
    .await?;

    Ok(view)
}
