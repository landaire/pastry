use std::path::Path;

use syntect::easy::HighlightLines;
use syntect::highlighting::Color;
use syntect::highlighting::Theme;
use syntect::html::ClassStyle;
use syntect::html::ClassedHTMLGenerator;
use syntect::html::css_for_theme_with_class_style;
use syntect::parsing::SyntaxReference;
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;
use two_face::theme::EmbeddedThemeName;

use crate::card::Run;
use crate::guess;
use crate::paste::FileName;
use crate::paste::Language;

const CLASS_STYLE: ClassStyle = ClassStyle::SpacedPrefixed { prefix: "hl-" };

/// Detects languages and renders highlighted HTML with the syntaxes and
/// themes that `bat` ships.
pub struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
    css: String,
}

impl Highlighter {
    pub fn new() -> Result<Self, syntect::Error> {
        let themes = two_face::theme::extra();
        let theme = themes.get(EmbeddedThemeName::MonokaiExtended).clone();
        let css = css_for_theme_with_class_style(&theme, CLASS_STYLE)?;

        Ok(Self { syntaxes: two_face::syntax::extra_newlines(), theme, css })
    }

    /// Style sheet for the classes in [`Highlighter::highlight`]'s output.
    pub fn css(&self) -> &str {
        &self.css
    }

    /// Names of the languages a user may choose, sorted.
    pub fn language_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> =
            self.syntaxes.syntaxes().iter().filter(|syntax| !syntax.hidden).map(|syntax| syntax.name.as_str()).collect();
        names.sort_unstable_by_key(|name| name.to_ascii_lowercase());
        names.dedup();

        names
    }

    /// Finds a language by a name or file extension that a user typed, such
    /// as `Rust`, `rust`, or `rs`.
    pub fn resolve(&self, token: &str) -> Option<Language> {
        let token = token.trim();
        let by_name = self.syntaxes.syntaxes().iter().find(|syntax| syntax.name.eq_ignore_ascii_case(token));
        let syntax = by_name.or_else(|| self.syntaxes.find_syntax_by_token(token))?;

        Some(Language::new(&syntax.name))
    }

    /// Picks a language from the file name, then from the first line (such
    /// as a `#!` line), then from the content.
    pub fn detect(&self, name: Option<&FileName>, text: &str) -> Option<Language> {
        if let Some(syntax) = name.and_then(|name| self.by_file_name(name)) {
            return Some(Language::new(&syntax.name));
        }

        let first_line = text.lines().next().unwrap_or_default();
        if let Some(syntax) = self.syntaxes.find_syntax_by_first_line(first_line) {
            return Some(Language::new(&syntax.name));
        }

        let guessed = guess::guess(text)?;
        let syntax = self.syntaxes.find_syntax_by_name(guessed)?;

        Some(Language::new(&syntax.name))
    }

    /// HTML for `text` with a `<span>` per token. Plain text is only escaped.
    pub fn highlight(&self, language: Option<&Language>, text: &str) -> Result<String, syntect::Error> {
        let syntax = language.and_then(|language| self.syntaxes.find_syntax_by_name(language.as_str()));
        let Some(syntax) = syntax else {
            return Ok(escape(text));
        };

        let mut generator = ClassedHTMLGenerator::new_with_class_style(syntax, &self.syntaxes, CLASS_STYLE);
        for line in LinesWithEndings::from(text) {
            generator.parse_html_for_line_which_includes_newline(line)?;
        }

        Ok(generator.finalize())
    }

    /// The first `count` lines of `text` as runs of text in the theme's
    /// colors, for a link preview image.
    pub fn colored_lines(&self, language: Option<&Language>, text: &str, count: usize) -> Result<Vec<Vec<Run>>, syntect::Error> {
        // Every theme `bat` ships sets a foreground. White on the dark card
        // would do if one did not.
        let foreground = self.theme.settings.foreground.unwrap_or(Color::WHITE);
        let syntax = language.and_then(|language| self.syntaxes.find_syntax_by_name(language.as_str()));
        let Some(syntax) = syntax else {
            let lines = text.lines().take(count).map(|line| vec![Run { color: foreground, text: line.to_owned() }]).collect();
            return Ok(lines);
        };

        let mut highlighter = HighlightLines::new(syntax, &self.theme);
        let mut lines = Vec::with_capacity(count);
        for line in LinesWithEndings::from(text).take(count) {
            let runs = highlighter
                .highlight_line(line, &self.syntaxes)?
                .into_iter()
                .map(|(style, piece)| Run { color: style.foreground, text: piece.trim_end_matches(['\r', '\n']).to_owned() })
                .collect();
            lines.push(runs);
        }

        Ok(lines)
    }

    fn by_file_name(&self, name: &FileName) -> Option<&SyntaxReference> {
        // Whole names such as `Makefile` and `Dockerfile` are listed among the
        // extensions, so the full name is tried first.
        let by_full_name = self.syntaxes.find_syntax_by_extension(name.as_str());
        let by_extension = || {
            let extension = Path::new(name.as_str()).extension()?.to_str()?;
            self.syntaxes.find_syntax_by_extension(extension)
        };

        by_full_name.or_else(by_extension)
    }
}

pub fn escape(text: &str) -> String {
    maud::html! { (text) }.into_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guessed_languages_exist() {
        let highlighter = Highlighter::new().unwrap();

        for name in guess::LANGUAGES {
            assert!(highlighter.syntaxes.find_syntax_by_name(name).is_some(), "no syntax named {name:?}");
        }
    }

    #[test]
    fn detects_languages() {
        let highlighter = Highlighter::new().unwrap();
        let cases: [(Option<&str>, &str); 22] = [
            (Some("main.rs"), "fn main() {}\n"),
            (Some("Makefile"), "all:\n\tcc main.c\n"),
            (Some("Dockerfile"), "FROM alpine\n"),
            (Some("flake.nix"), "{ }\n"),
            (Some("notes.MD"), "hello\n"),
            (Some("README"), "plain words\n"),
            (None, "#!/usr/bin/env python3\nprint('hi')\n"),
            (None, "#!/bin/sh\necho hi\n"),
            (None, "{\"key\": [1, 2, 3]}\n"),
            (None, "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n"),
            (None, "use std::io;\n\nfn main() {\n    let mut line = String::new();\n    io::stdin().read_line(&mut line).unwrap();\n}\n"),
            (None, "import os\n\ndef main():\n    print(os.getcwd())\n\nif __name__ == '__main__':\n    main()\n"),
            (None, "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tx := 1\n\tfmt.Println(x)\n}\n"),
            (None, "#include <stdio.h>\n\nint main(void) {\n    printf(\"hi\\n\");\n    return 0;\n}\n"),
            (None, "#include <iostream>\n\nint main() {\n    std::cout << \"hi\" << std::endl;\n}\n"),
            (None, "const express = require('express');\nconst app = express();\napp.get('/', (req, res) => res.send('hi'));\nconsole.log('ready');\n"),
            (None, "# Title\n\nSome *text* with a [link](https://example.com).\n\n## Section\n\n```\ncode\n```\n"),
            (None, "SELECT id, name\nFROM users\nWHERE id = 1;\n"),
            (None, "name: build\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n"),
            (None, "[package]\nname = \"pastry\"\nversion = \"0.1.0\"\n"),
            (None, "{ pkgs, ... }:\n{\n  packages = [ pkgs.hello ];\n  inherit (pkgs) lib;\n}\n"),
            (None, "just some words\nthat are not code\n"),
        ];

        let results: Vec<String> = cases
            .iter()
            .map(|(name, text)| {
                let file_name = name.and_then(FileName::parse);
                let language = highlighter.detect(file_name.as_ref(), text);
                let first_line = text.lines().next().unwrap_or_default();
                format!("{name:?} {first_line:?} -> {:?}", language.as_ref().map(Language::as_str))
            })
            .collect();

        insta::assert_snapshot!(results.join("\n"));
    }

    #[test]
    fn resolves_user_language_names() {
        let highlighter = Highlighter::new().unwrap();
        let tokens = ["rust", "Rust", "rs", "py", "python", "C++", "cpp", "js", "ts", "nix", "md", "nonsense"];

        let results: Vec<String> = tokens
            .iter()
            .map(|token| format!("{token:?} -> {:?}", highlighter.resolve(token).as_ref().map(Language::as_str)))
            .collect();

        insta::assert_snapshot!(results.join("\n"));
    }

    #[test]
    fn highlights_into_classed_spans() {
        let highlighter = Highlighter::new().unwrap();

        let html = highlighter.highlight(Some(&Language::new("Rust")), "let x = \"<b>\";\n").unwrap();

        insta::assert_snapshot!(html);
    }
}
