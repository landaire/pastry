use axum::http::StatusCode;
use jiff::Timestamp;
use maud::DOCTYPE;
use maud::Html;
use maud::html;
use pastry_core::LinkPreview;
use pastry_core::PasteId;
use pastry_core::PublicId;
use pastry_core::Visibility;
use pastry_core::field;

use crate::ago;
use crate::card;
use crate::devices::Device;
use crate::devices::UserCode;
use crate::devices::WaitingDevice;
use crate::markdown::Heading;
use crate::paste::FileKind;
use crate::paste::FileRecord;
use crate::paste::PasteRecord;
use crate::tree;
use crate::tree::TreeEntry;
use crate::view::FileView;
use crate::view::TextMode;

const INPUT: &str = "border border-neutral-700 bg-neutral-950 px-2 py-1 text-neutral-200 placeholder:text-neutral-500 focus:border-green-500 focus:outline-none";
const LINK: &str = "text-neutral-300 underline decoration-neutral-600 underline-offset-2 hover:text-green-400 pointer-coarse:py-2";
const MUTED: &str = "text-neutral-400";
const PANEL: &str = "border border-neutral-700";
const HEADING: &str = "mt-6 mb-2 text-neutral-200";
const CODE: &str = "bg-neutral-800 px-1 text-neutral-200";
const BUTTON: &str = "border border-green-600 px-3 py-1 text-green-400 hover:bg-green-600 hover:text-black";

/// Style sheet and script addresses, which carry a content version for
/// caching.
pub struct Assets {
    pub site_css: String,
    pub highlight_css: String,
    pub site_js: String,
}

/// Who a page is shown to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Viewer {
    /// The browser holds a session, so it can upload and manage devices.
    Owner,

    Visitor,
}

pub struct HomePage<'a> {
    pub viewer: Viewer,
    pub recent: &'a [(PublicId, PasteRecord)],
    pub languages: &'a [&'a str],
}

/// The page that approves device logins and lists the devices.
pub enum DevicePage<'a> {
    /// The browser has no session yet. Unlocking returns to this page.
    SignIn,

    EnterCode { devices: &'a [Device] },
    Confirm { user_code: &'a UserCode, device: &'a WaitingDevice },
    Unknown,
    Decided { approved: bool },
}

pub struct PastePage<'a> {
    pub viewer: Viewer,
    pub id: PasteId,
    pub record: &'a PasteRecord,
    pub index: usize,
    pub view: &'a FileView,
    pub mode: TextMode,

    /// Scheme and host of the request, such as `https://paste.example.com`.
    /// Link previews need absolute addresses. `None` when the request had
    /// no usable `Host`.
    pub origin: Option<&'a str>,
}

pub fn view_path(id: PasteId, index: usize) -> String {
    match index {
        0 => format!("/{id}"),
        _ => format!("/{id}/{index}"),
    }
}

pub fn raw_path(id: PasteId, index: usize) -> String {
    format!("/raw/{id}/{index}")
}

pub fn preview_path(id: PasteId, index: usize) -> String {
    format!("/preview/{id}/{index}")
}

pub fn home(assets: &Assets, page: &HomePage<'_>) -> Html {
    let body = html! {
        @if page.viewer == Viewer::Owner {
            form method="post" action="/new" enctype="multipart/form-data" class="flex flex-col gap-2" {
                div class="flex flex-col gap-2 sm:flex-row" {
                    input class={ (INPUT) " min-w-0 flex-1" } type="text" name=(field::TITLE) placeholder="title";
                    input class={ (INPUT) " min-w-0 flex-1" } type="text" name=(field::NAME) placeholder="file name, such as main.rs";
                    input class={ (INPUT) " min-w-0 flex-1" } type="text" name=(field::LANGUAGE) list="languages" placeholder="language (detected)";
                }
                // The visibility precedes the text and files, as the server requires.
                div class="flex flex-wrap gap-x-6 gap-y-2" {
                    label class={ "flex items-start gap-2 " (MUTED) } {
                        input class="mt-0.5 shrink-0 accent-green-500" type="checkbox" name=(field::VISIBILITY) value=(Visibility::Public.as_str());
                        "public: numbered, listed below, and stored unencrypted"
                    }
                    label class={ "flex items-start gap-2 " (MUTED) } {
                        input class="mt-0.5 shrink-0 accent-green-500" type="checkbox" name=(field::PREVIEW) value=(LinkPreview::Hidden.as_str());
                        "hide link previews on chat and social sites"
                    }
                }
                datalist id="languages" {
                    @for language in page.languages {
                        option value=(language) {}
                    }
                }
                textarea class={ (INPUT) " min-h-80 w-full resize-y" } name=(field::TEXT) rows="20" spellcheck="false" placeholder="paste text here" {}
                div class="flex flex-wrap items-center gap-x-6 gap-y-2" {
                    label class=(MUTED) {
                        "files "
                        input class="max-w-full text-neutral-400 file:mr-2 file:border file:border-neutral-700 file:bg-neutral-950 file:px-2 file:py-1 file:text-neutral-300 file:hover:border-neutral-500" type="file" name=(field::FILE) multiple;
                    }
                    button class=(BUTTON) type="submit" { "paste" }
                }
            }
        } @else {
            (login_form("/"))
            p class={ "mt-2 " (MUTED) } { "Unlocking needs the master token. Viewing a paste needs only its link." }
        }

        h2 class=(HEADING) { "recent public pastes" }
        @if page.recent.is_empty() {
            p class=(MUTED) { "none yet" }
        }
        ul class="flex flex-col gap-1" {
            @for (id, record) in page.recent {
                li class="flex flex-wrap items-baseline gap-x-4" {
                    a class="group flex min-w-0 gap-x-4 pointer-coarse:py-2" href=(view_path(PasteId::Public(*id), 0)) {
                        span class="shrink-0 text-green-400" { (id) }
                        span class="min-w-0 wrap-anywhere text-neutral-200 underline decoration-neutral-600 underline-offset-2 group-hover:text-green-400" { (title_or_first_name(record)) }
                    }
                    span class=(MUTED) { (file_count(record.manifest.files.len())) }
                    span class=(MUTED) { (time_ago(record.created)) }
                }
            }
        }
    };

    layout(assets, page.viewer, "pastry", html! {}, body)
}

pub fn paste(assets: &Assets, page: &PastePage<'_>) -> Html {
    let id = page.id;
    let record = page.record;
    let files = &record.manifest.files;
    let file = &files[page.index];
    // Some sites read the page's title when they make a preview.
    let title = match record.manifest.preview {
        LinkPreview::Shown => paste_title(record, page.index),
        LinkPreview::Hidden => "pastry".to_owned(),
    };
    let in_directories = files.iter().any(|file| file.directory.is_some());

    let body = html! {
        div class="mb-3 flex flex-wrap gap-x-4" {
            @match id {
                PasteId::Public(id) => { span class="text-green-400" { (id) } }
                // The ID is the paste's secret, so it is not shown where a
                // screenshot would give it away.
                PasteId::Private(_) => { span class="text-green-400" { "private" } }
            }
            @if let Some(title) = &record.manifest.title {
                span class="min-w-0 wrap-anywhere text-neutral-100" { (title.as_str()) }
            }
            span class=(MUTED) { (time_ago(record.created)) }
            @if id.is_public() {
                span class=(MUTED) { "public" }
            }
            @if files.len() > 1 {
                span class=(MUTED) { (file_count(files.len())) }
            }
        }

        @if in_directories {
            div class="flex flex-col gap-3 lg:flex-row lg:items-start" {
                nav class={ (PANEL) " max-h-64 overflow-y-auto py-1 lg:sticky lg:top-3 lg:max-h-[calc(100vh-1.5rem)] lg:w-64 lg:shrink-0" } aria-label="files" data-files {
                    (file_tree(id, files, page.index))
                }
                div class="min-w-0 flex-1" data-file-content { (file_content(page, file)) }
            }
        } @else {
            @if files.len() > 1 {
                nav class="flex overflow-x-auto" aria-label="files" data-files {
                    @for (index, other) in files.iter().enumerate() {
                        @if index == page.index {
                            span class="max-w-72 shrink-0 truncate border border-neutral-700 border-t-2 border-t-green-500 border-b-transparent px-3 py-1 text-neutral-100 not-first:border-l-0 focus-visible:-outline-offset-2 pointer-coarse:py-2" title=(file_label(other, index)) aria-current="page" tabindex="-1" { (file_label(other, index)) }
                        } @else {
                            a class="max-w-72 shrink-0 truncate border border-neutral-700 bg-neutral-800 px-3 py-1 text-neutral-400 not-first:border-l-0 hover:bg-neutral-700 hover:text-neutral-100 focus-visible:-outline-offset-2 aria-busy:animate-pulse aria-busy:border-t-green-500 aria-busy:text-neutral-100 pointer-coarse:py-2" title=(file_label(other, index)) href=(view_path(id, index)) data-bytes=(other.size.bytes()) { (file_label(other, index)) }
                        }
                    }
                    // Continues the line under the tabs to the right edge.
                    span class="min-w-0 flex-1 border-b border-neutral-700" {}
                }
            }
            div data-file-content { (file_content(page, file)) }
        }
    };

    layout(assets, page.viewer, &title, preview_meta(page, &title), body)
}

/// The shown file's details, links, and contents.
fn file_content(page: &PastePage<'_>, file: &FileRecord) -> Html {
    let id = page.id;
    let raw = raw_path(id, page.index);
    let path = file_path(file, page.index);

    html! {
        div class={ "flex flex-wrap items-baseline gap-x-4 py-1 " (MUTED) } {
            span class="min-w-0 wrap-anywhere text-neutral-200" { (path) }
            span { (file_type(file)) }
            span { (file.size) }
            @if let FileView::Code { lines, .. } = page.view {
                span { (lines) (if *lines == 1 { " line" } else { " lines" }) }
            }
            // The links wrap to the next line together.
            span class="ml-auto flex gap-x-4" {
                @if file.kind() == FileKind::Markdown {
                    @match page.mode {
                        TextMode::Rendered => {
                            a class=(LINK) href={ (view_path(id, page.index)) "?view=source" } { "source" }
                        }
                        TextMode::Source => {
                            a class=(LINK) href=(view_path(id, page.index)) { "rendered" }
                        }
                    }
                }
                a class=(LINK) href=(raw) { "raw" }
                a class=(LINK) href={ (raw) "?download" } { "download" }
            }
        }

        @match page.view {
            FileView::Code { html, lines } => {
                div class={ (PANEL) " flex overflow-x-auto leading-5" } {
                    // The line numbers stay in view while long lines scroll.
                    pre class="sticky left-0 select-none border-r border-neutral-700 bg-neutral-900 p-2 text-right text-neutral-500" {
                        @for number in 1..=*lines {
                            a id={ "L" (number) } class="hover:text-neutral-200" href={ "#L" (number) } { (number) }
                            "\n"
                        }
                    }
                    pre class="flex-1 px-3 py-2" { code { (html) } }
                }
            }
            FileView::Markdown { html, outline } => {
                div class="flex flex-col gap-3 xl:flex-row xl:items-start" {
                    @if outline.len() > 1 {
                        (contents(outline))
                    }
                    article class={ (PANEL) " markdown min-w-0 flex-1 px-4 py-3" } { (html) }
                }
            }
            FileView::TooLarge => {
                p class={ (PANEL) " px-4 py-3 " (MUTED) } { "This file is too large to show here. Use " a class=(LINK) href=(raw) { "raw" } "." }
            }
            FileView::Image => {
                img class={ (PANEL) " max-w-full" } src=(raw) alt=(path);
            }
            FileView::Video => {
                video class={ (PANEL) " max-h-[80vh] max-w-full" } src=(raw) controls preload="metadata" {}
            }
            FileView::Audio => {
                audio class="w-full" src=(raw) controls preload="metadata" {}
            }
            FileView::Pdf => {
                iframe class={ (PANEL) " h-[80vh] w-full" } src=(raw) title=(path) {}
            }
            FileView::Binary => {
                p class={ (PANEL) " px-4 py-3 " (MUTED) } { "Binary file. Use " a class=(LINK) href={ (raw) "?download" } { "download" } "." }
            }
        }
    }
}

/// Links to a paste's files under their directories, with the shown file
/// marked.
fn file_tree(id: PasteId, files: &[FileRecord], shown: usize) -> Html {
    // Deeper lines keep the last indent.
    const INDENT: [&str; 8] = ["", "pl-3", "pl-6", "pl-9", "pl-12", "pl-15", "pl-18", "pl-21"];

    html! {
        ul {
            @for row in tree::rows(files) {
                @let indent = INDENT[row.depth.min(INDENT.len() - 1)];
                @match row.entry {
                    TreeEntry::Directory(name) => {
                        li class=(indent) {
                            span class="block truncate border-l-2 border-transparent px-2 text-neutral-400 pointer-coarse:py-1" title=(name) { (name) "/" }
                        }
                    }
                    TreeEntry::File(index) => {
                        @let file = &files[index];
                        li class=(indent) {
                            @if index == shown {
                                span class="block truncate border-l-2 border-green-500 bg-neutral-800 px-2 text-neutral-100 focus-visible:-outline-offset-2 pointer-coarse:py-1.5" title=(file_path(file, index)) aria-current="page" tabindex="-1" { (file_label(file, index)) }
                            } @else {
                                a class="block truncate border-l-2 border-transparent px-2 text-neutral-300 hover:bg-neutral-800 hover:text-neutral-100 focus-visible:-outline-offset-2 aria-busy:animate-pulse aria-busy:border-green-500 aria-busy:text-neutral-100 pointer-coarse:py-1.5" title=(file_path(file, index)) href=(view_path(id, index)) data-bytes=(file.size.bytes()) { (file_label(file, index)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn device(assets: &Assets, page: &DevicePage<'_>) -> Html {
    let viewer = match page {
        DevicePage::SignIn => Viewer::Visitor,
        DevicePage::EnterCode { .. } | DevicePage::Confirm { .. } | DevicePage::Unknown | DevicePage::Decided { .. } => Viewer::Owner,
    };

    let body = html! {
        h2 class="mb-2 text-neutral-200" { "add a device" }
        @match page {
            DevicePage::SignIn => {
                p class={ "mb-3 " (MUTED) } { "Unlock this browser with the master token to approve a device." }
                (login_form("/device"))
            }
            DevicePage::EnterCode { devices } => {
                p class={ "mb-3 " (MUTED) } { "Run " code class=(CODE) { "pastry login" } " on a machine and enter the code it prints." }
                (code_form())
                (device_list(devices))

                h2 class=(HEADING) { "command line" }
                pre class={ (PANEL) " max-w-2xl overflow-x-auto p-3 " (MUTED) } {
                    "$ cat notes.txt | pastry\n"
                    "$ pastry main.rs README.md screenshot.png\n"
                    "$ pastry --public --title 'build log' build.log"
                }
            }
            DevicePage::Confirm { user_code, device } => {
                p {
                    "The device " span class="text-neutral-100" { (device.name.as_str()) }
                    " asks to upload pastes. It asked from " span class="text-neutral-100" { (device.address) }
                    " " (time_ago(device.asked)) "."
                }
                div class="mt-3 flex gap-4" {
                    @for (decision, class) in [("approve", BUTTON), ("deny", "border border-neutral-600 px-3 py-1 hover:border-red-400 hover:text-red-400")] {
                        form method="post" action="/device/decide" {
                            input type="hidden" name="code" value=(user_code.as_str());
                            input type="hidden" name="decision" value=(decision);
                            button class=(class) type="submit" { (decision) }
                        }
                    }
                }
            }
            DevicePage::Unknown => {
                p class="mb-3 text-red-400" { "No device is waiting with that code. It may have expired. Run " code class=(CODE) { "pastry login" } " again." }
                (code_form())
            }
            DevicePage::Decided { approved } => {
                @if *approved {
                    p { "Approved. The device can upload now. You can close this tab." }
                } @else {
                    p { "Denied. The device was not added." }
                }
            }
        }
    };

    layout(assets, viewer, "pastry: devices", html! {}, body)
}

/// The devices allowed to upload, each with a button that revokes it.
fn device_list(devices: &[Device]) -> Html {
    html! {
        h2 class=(HEADING) { "devices" }
        @if devices.is_empty() {
            p class=(MUTED) { "none yet" }
        }
        ul class="flex flex-col gap-1" {
            @for device in devices {
                li class="flex flex-wrap items-baseline gap-x-4" {
                    span class="min-w-0 wrap-anywhere text-neutral-200" { (device.name.as_str()) }
                    span class=(MUTED) { "added " (time_ago(device.created)) }
                    span class=(MUTED) {
                        @match device.last_used {
                            Some(used) => { "last upload " (time_ago(used)) }
                            None => { "never used" }
                        }
                    }
                    form method="post" action="/device/revoke" {
                        input type="hidden" name="id" value=(device.id.get());
                        button class="text-neutral-300 underline decoration-neutral-600 underline-offset-2 hover:text-red-400 pointer-coarse:py-2" type="submit" { "revoke" }
                    }
                }
            }
        }
    }
}

/// A failed request. Its header is the visitor's, since a request can fail
/// before the browser's session is checked.
pub fn error(assets: &Assets, status: StatusCode, message: &str) -> Html {
    let body = html! {
        p class="text-red-400" { (status.as_u16()) " " (status.canonical_reason().unwrap_or("error")) }
        p class="mt-2" { (message) }
        p class="mt-4" { a class=(LINK) href="/" { "front page" } }
    };

    layout(assets, Viewer::Visitor, "pastry: error", html! {}, body)
}

fn layout(assets: &Assets, viewer: Viewer, title: &str, head: Html, body: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" class="bg-neutral-900" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                (head)
                link rel="stylesheet" href=(assets.site_css);
                link rel="stylesheet" href=(assets.highlight_css);
                script type="module" src=(assets.site_js) {}
            }
            body class="min-h-screen bg-neutral-900 font-mono text-sm text-neutral-300" {
                div class="px-4 py-3" {
                    header class="mb-4 flex items-baseline gap-4 border-b border-neutral-700 pb-2" {
                        a class="font-bold text-green-400 pointer-coarse:py-2" href="/" { "pastry" }
                        @if viewer == Viewer::Owner {
                            a class=(LINK) href="/" { "new" }
                            a class=(LINK) href="/device" { "devices" }
                            form method="post" action="/logout" class="ml-auto" {
                                button class=(LINK) type="submit" title="lock this browser" { "lock" }
                            }
                        }
                    }
                    main { (body) }
                }
            }
        }
    }
}

fn login_form(return_to: &str) -> Html {
    html! {
        form method="post" action="/login" class="flex max-w-lg gap-2" {
            input type="hidden" name="return_to" value=(return_to);
            // A password field lets a password manager fill in the token.
            input class={ (INPUT) " min-w-0 flex-1" } type="password" name="token" placeholder="master token" autocomplete="current-password" required;
            button class=(BUTTON) type="submit" { "unlock" }
        }
    }
}

fn code_form() -> Html {
    html! {
        form method="post" action="/device/code" class="flex max-w-lg gap-2" {
            input class={ (INPUT) " min-w-0 flex-1" } type="text" name="code" placeholder="code, such as BCDF-GHJK" autocomplete="off" autofocus required;
            button class=(BUTTON) type="submit" { "continue" }
        }
    }
}

/// Links to the headings of a Markdown document, indented by level. Beside
/// the document on wide screens and above it otherwise.
fn contents(outline: &[Heading]) -> Html {
    const INDENT: [&str; 6] = ["", "pl-3", "pl-6", "pl-9", "pl-12", "pl-15"];

    let Some(top) = outline.iter().map(|heading| heading.level as usize).min() else {
        return html! {};
    };

    html! {
        nav class={ (PANEL) " px-3 py-2 xl:sticky xl:top-3 xl:order-last xl:max-h-[calc(100vh-1.5rem)] xl:w-72 xl:shrink-0 xl:overflow-y-auto" } aria-label="contents" {
            p class={ "mb-1 " (MUTED) } { "contents" }
            ul {
                @for heading in outline {
                    li class=(INDENT[heading.level as usize - top]) {
                        a class="block py-0.5 text-neutral-300 hover:text-green-400 pointer-coarse:py-1.5" href={ "#" (heading.anchor.as_str()) } { (heading.text) }
                    }
                }
            }
        }
    }
}

fn file_label(file: &FileRecord, index: usize) -> String {
    match &file.name {
        Some(name) => name.to_string(),
        None => format!("file {}", index + 1),
    }
}

/// The file's directory and label, such as `src/main.rs`.
fn file_path(file: &FileRecord, index: usize) -> String {
    let label = file_label(file, index);

    match &file.directory {
        Some(directory) => format!("{}/{label}", directory.as_str()),
        None => label,
    }
}

/// The paste's title, else the shown file's path, else the first file name.
/// A private paste's ID is its secret, so it stays out of the title.
pub fn paste_title(record: &PasteRecord, index: usize) -> String {
    let file = &record.manifest.files[index];

    match (&record.manifest.title, &file.name) {
        (None, Some(_)) => file_path(file, index),
        _ => title_or_first_name(record).to_owned(),
    }
}

/// What a link preview says about the shown file, such as
/// `rust, 3.4 KiB, 5 files`. The path leads when the title is not the path.
pub fn preview_description(record: &PasteRecord, index: usize) -> String {
    let files = &record.manifest.files;
    let file = &files[index];

    let mut description = String::new();
    if record.manifest.title.is_some() || file.name.is_none() {
        description.push_str(&file_path(file, index));
        description.push_str(": ");
    }
    description.push_str(&format!("{}, {}", file_type(file), file.size));
    if files.len() > 1 {
        description.push_str(&format!(", {}", file_count(files.len())));
    }

    description
}

/// Open Graph and Twitter tags, which chat and social sites read to preview
/// a shared link. A paste whose uploader hid previews gets only the site's
/// name.
fn preview_meta(page: &PastePage<'_>, title: &str) -> Html {
    let record = page.record;
    if record.manifest.preview == LinkPreview::Hidden {
        return html! {
            meta property="og:site_name" content="pastry";
            meta property="og:title" content="pastry";
            meta property="og:description" content="The uploader hid the preview of this paste.";
        };
    }

    let file = &record.manifest.files[page.index];
    let absolute = |path: String| page.origin.map(|origin| format!("{origin}{path}"));
    // Sites show raster images, so an SVG image gets a card like any other file.
    let shows_itself = file.kind() == FileKind::Image && file.media_type.as_str() != "image/svg+xml";
    let image = match shows_itself {
        true => absolute(raw_path(page.id, page.index)),
        false => absolute(preview_path(page.id, page.index)),
    };
    let is_card = !shows_itself && file.kind() != FileKind::Video;
    let video = match file.kind() {
        FileKind::Video => absolute(raw_path(page.id, page.index)),
        _ => None,
    };

    html! {
        meta property="og:site_name" content="pastry";
        meta property="og:type" content=(if video.is_some() { "video.other" } else { "website" });
        meta property="og:title" content=(title);
        meta property="og:description" content=(preview_description(record, page.index));
        @if let Some(url) = absolute(view_path(page.id, page.index)) {
            meta property="og:url" content=(url);
        }
        @if let Some(image) = image {
            meta property="og:image" content=(image);
            @if is_card {
                meta property="og:image:width" content=(card::WIDTH);
                meta property="og:image:height" content=(card::HEIGHT);
            }
            meta name="twitter:card" content="summary_large_image";
        }
        @if let Some(video) = video {
            meta property="og:video" content=(video);
            meta property="og:video:type" content=(file.media_type.as_str());
        }
    }
}

/// The file's language, else `plain text` or its media type.
fn file_type(file: &FileRecord) -> &str {
    match &file.language {
        Some(language) => language.as_str(),
        None if file.media_type.is_text() => "plain text",
        None => file.media_type.as_str(),
    }
}

fn title_or_first_name(record: &PasteRecord) -> &str {
    if let Some(title) = &record.manifest.title {
        return title.as_str();
    }

    record.manifest.files.iter().find_map(|file| file.name.as_ref()).map_or("untitled", |name| name.as_str())
}

fn file_count(count: usize) -> String {
    match count {
        1 => "1 file".to_owned(),
        _ => format!("{count} files"),
    }
}

/// When something happened, as how long ago it was. The element's `datetime`
/// is the exact time in UTC, and so is its tooltip until the page script
/// puts the reader's local time there.
fn time_ago(time: Timestamp) -> Html {
    let utc = time.strftime("%Y-%m-%d %H:%M:%S UTC").to_string();

    html! {
        time class="cursor-help" datetime=(time) title=(utc) {
            @match ago::ago(time, Timestamp::now()) {
                Some(ago) => (ago),
                None => (utc),
            }
        }
    }
}
