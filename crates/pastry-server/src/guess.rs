//! Language guesses for text that has no file name and no telling first line.
//! Each language scores one or more points per line that looks like it.

/// Lines examined.
const MAX_LINES: usize = 400;

/// Least score a guess needs.
const MIN_SCORE: u32 = 3;

struct Profile {
    language: &'static str,
    rules: &'static [(fn(&Line<'_>) -> bool, u32)],
}

struct Line<'a> {
    /// Without leading white space.
    text: &'a str,
    lower: String,
}

/// Every language a guess may name, for checking against the syntax set.
#[cfg(test)]
pub const LANGUAGES: &[&str] = &["JSON", "HTML", "XML", "Diff", "Rust", "Python", "Go", "C", "C++", "JavaScript", "TypeScript", "Bourne Again Shell (bash)", "Nix", "YAML", "TOML", "SQL", "Java", "Markdown", "Dockerfile", "Ruby"];

const PROFILES: &[Profile] = &[
    Profile {
        language: "Rust",
        rules: &[
            (|line| line.text.starts_with("fn ") || line.text.starts_with("pub fn "), 2),
            (|line| line.text.starts_with("use ") && line.text.contains("::"), 2),
            (|line| line.text.contains("let mut "), 2),
            (|line| line.text.starts_with("impl ") || line.text.starts_with("impl<"), 2),
            (|line| line.text.starts_with("#[derive("), 3),
            (|line| line.text.contains("&mut ") || line.text.contains("&self"), 1),
            (|line| line.text.contains(".unwrap()") || line.text.contains("Some("), 1),
        ],
    },
    Profile {
        language: "Python",
        rules: &[
            (|line| line.text.starts_with("def ") && line.text.ends_with(':'), 2),
            (|line| line.text.starts_with("import ") && !line.text.ends_with(';'), 1),
            (|line| line.text.starts_with("from ") && line.text.contains(" import "), 2),
            (|line| line.text.starts_with("class ") && line.text.ends_with(':'), 2),
            (|line| line.text.starts_with("elif ") || line.text.contains("__name__") || line.text.contains("__init__"), 2),
            (|line| line.text.contains("self."), 1),
            (|line| line.text.starts_with("print(") || line.text.contains(" print("), 1),
        ],
    },
    Profile {
        language: "Go",
        rules: &[
            (|line| line.text.starts_with("package "), 2),
            (|line| line.text.starts_with("func "), 2),
            (|line| line.text.contains(" := "), 1),
            (|line| line.text.contains("fmt."), 2),
            (|line| line.text.contains("err != nil"), 2),
        ],
    },
    Profile {
        language: "C",
        rules: &[
            (|line| line.text.starts_with("#include <std") || line.text.starts_with("#include \""), 2),
            (|line| line.text.starts_with("#include "), 1),
            (|line| line.text.contains("printf(") || line.text.contains("malloc(") || line.text.contains("free("), 2),
            (|line| line.text.starts_with("int main(") || line.text.starts_with("static ") || line.text.starts_with("#define "), 1),
        ],
    },
    Profile {
        language: "C++",
        rules: &[
            (|line| line.text.starts_with("#include <iostream>") || line.text.starts_with("#include <vector>"), 3),
            (|line| line.text.starts_with("#include "), 1),
            (|line| line.text.contains("std::"), 2),
            (|line| line.text.starts_with("template") || line.text.starts_with("namespace "), 2),
            (|line| line.text.contains("nullptr") || line.text.contains("cout <<"), 2),
        ],
    },
    Profile {
        language: "JavaScript",
        rules: &[
            (|line| line.text.contains("console.log("), 2),
            (|line| line.text.contains("require("), 2),
            (|line| line.text.starts_with("const ") || line.text.starts_with("let "), 1),
            (|line| line.text.contains("function ") || line.text.contains(") => "), 1),
            (|line| line.text.contains("document.") || line.text.contains("window."), 2),
            (|line| line.text.starts_with("export default") || line.text.starts_with("module.exports"), 2),
        ],
    },
    Profile {
        language: "TypeScript",
        rules: &[
            (|line| line.text.contains(": string") || line.text.contains(": number") || line.text.contains(": boolean"), 2),
            (|line| line.text.starts_with("interface ") || line.text.starts_with("export interface "), 3),
            (|line| line.text.starts_with("type ") && line.text.contains(" = "), 2),
            (|line| line.text.starts_with("const ") || line.text.starts_with("let "), 1),
            (|line| line.text.starts_with("import ") && line.text.contains(" from "), 1),
        ],
    },
    Profile {
        language: "Bourne Again Shell (bash)",
        rules: &[
            (|line| line.text.starts_with("echo "), 2),
            (|line| line.text == "fi" || line.text == "done" || line.text == "then" || line.text.ends_with("; then"), 2),
            (|line| line.text.starts_with("if [") || line.text.starts_with("export "), 2),
            (|line| line.text.contains("$(") || line.text.contains("${"), 1),
            (|line| line.text.starts_with("cd ") || line.text.starts_with("sudo ") || line.text.contains(" | grep "), 1),
        ],
    },
    Profile {
        language: "Nix",
        rules: &[
            (|line| line.text.contains("pkgs."), 2),
            (|line| line.text.contains("mkDerivation") || line.text.contains("callPackage"), 3),
            (|line| line.text.starts_with("inherit ") || line.text.contains("{ pkgs") || line.text.contains("...}:"), 2),
            (|line| line.text.contains("lib."), 1),
        ],
    },
    Profile {
        language: "YAML",
        rules: &[
            (|line| line.text == "---", 2),
            (|line| is_mapping_key(line.text, ':'), 1),
            (|line| line.text.starts_with("- ") && is_mapping_key(&line.text[2..], ':'), 1),
        ],
    },
    Profile {
        language: "TOML",
        rules: &[
            (|line| is_table_header(line.text), 2),
            (|line| is_mapping_key(line.text, '='), 1),
        ],
    },
    Profile {
        language: "SQL",
        rules: &[
            (|line| line.lower.starts_with("select ") || line.lower.starts_with("insert into ") || line.lower.starts_with("update "), 2),
            (|line| line.lower.starts_with("create table") || line.lower.starts_with("alter table") || line.lower.starts_with("delete from"), 3),
            (|line| line.lower.starts_with("from ") || line.lower.starts_with("where ") || line.lower.contains(" join "), 1),
        ],
    },
    Profile {
        language: "Java",
        rules: &[
            (|line| line.text.starts_with("public class ") || line.text.starts_with("public interface "), 3),
            (|line| line.text.contains("System.out."), 3),
            (|line| line.text.starts_with("import java"), 3),
            (|line| line.text.starts_with("private ") || line.text.starts_with("public "), 1),
        ],
    },
    Profile {
        language: "Markdown",
        rules: &[
            (|line| line.text.starts_with("# ") || line.text.starts_with("## ") || line.text.starts_with("### "), 1),
            (|line| line.text.starts_with("```"), 2),
            (|line| line.text.contains("](") , 2),
            (|line| line.text.starts_with("- [ ] ") || line.text.starts_with("- [x] ") || line.text.starts_with("> "), 1),
        ],
    },
    Profile {
        language: "Dockerfile",
        rules: &[
            (|line| line.text.starts_with("FROM "), 3),
            (|line| ["RUN ", "COPY ", "WORKDIR ", "ENTRYPOINT ", "CMD ", "ENV ", "EXPOSE "].iter().any(|word| line.text.starts_with(word)), 2),
        ],
    },
    Profile {
        language: "Ruby",
        rules: &[
            (|line| line.text.starts_with("require '") || line.text.starts_with("require \""), 2),
            (|line| line.text.contains(" do |") || line.text.ends_with(" do"), 2),
            (|line| line.text.starts_with("puts "), 2),
            (|line| line.text == "end", 1),
        ],
    },
];

pub fn guess(text: &str) -> Option<&'static str> {
    let trimmed = text.trim_start();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(language) = guess_by_structure(text, trimmed) {
        return Some(language);
    }

    let mut scores = vec![0u32; PROFILES.len()];
    for raw in text.lines().take(MAX_LINES) {
        let text = raw.trim_start();
        if text.is_empty() {
            continue;
        }

        let line = Line { text: text.trim_end(), lower: text.to_ascii_lowercase() };
        for (score, profile) in scores.iter_mut().zip(PROFILES) {
            *score += profile.rules.iter().filter(|(applies, _)| applies(&line)).map(|(_, points)| points).sum::<u32>();
        }
    }

    let mut ranked: Vec<(u32, &'static str)> =
        scores.into_iter().zip(PROFILES).map(|(score, profile)| (score, profile.language)).collect();
    ranked.sort_unstable_by(|left, right| right.0.cmp(&left.0));

    let (best_score, best) = ranked[0];
    let runner_up = ranked.get(1).map_or(0, |(score, _)| *score);
    if best_score < MIN_SCORE || best_score == runner_up {
        return None;
    }

    Some(best)
}

/// Formats recognized by their overall shape rather than by keywords.
fn guess_by_structure(text: &str, trimmed: &str) -> Option<&'static str> {
    let opens_json = trimmed.starts_with('{') || trimmed.starts_with('[');
    if opens_json && serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
        return Some("JSON");
    }

    let start: String = trimmed.chars().take(16).collect::<String>().to_ascii_lowercase();
    if start.starts_with("<!doctype html") || start.starts_with("<html") {
        return Some("HTML");
    }

    if start.starts_with("<?xml") {
        return Some("XML");
    }

    let has_line = |prefix: &str| text.lines().take(MAX_LINES).any(|line| line.starts_with(prefix));
    if text.starts_with("diff ") || (has_line("--- ") && has_line("+++ ") && has_line("@@ ")) {
        return Some("Diff");
    }

    None
}

/// `key: value` or `key = value`, where the key is a bare word.
fn is_mapping_key(text: &str, separator: char) -> bool {
    let Some((key, _)) = text.split_once(separator) else {
        return false;
    };
    let key = key.trim_end();

    !key.is_empty() && key.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '"'))
}

/// `[table]` or `[[array.of.tables]]`.
fn is_table_header(text: &str) -> bool {
    let inner = text.trim_start_matches('[').trim_end_matches(']');

    text.starts_with('[')
        && text.ends_with(']')
        && !inner.is_empty()
        && inner.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '"'))
}
