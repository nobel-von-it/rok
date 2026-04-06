use serde::Serialize;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Language {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
    pub line_comment: &'static str,
    pub multi_line: Option<(&'static str, &'static str)>,
}

pub const LANGUAGES: &[Language] = &[
    Language {
        name: "Rust",
        extensions: &["rs"],
        line_comment: "//",
        multi_line: Some(("/*", "*/")),
    },
    Language {
        name: "Python",
        extensions: &["py"],
        line_comment: "#",
        multi_line: None,
    },
    Language {
        name: "JavaScript",
        extensions: &["js", "jsx"],
        line_comment: "//",
        multi_line: Some(("/*", "*/")),
    },
    Language {
        name: "TypeScript",
        extensions: &["ts", "tsx"],
        line_comment: "//",
        multi_line: Some(("/*", "*/")),
    },
    Language {
        name: "HTML",
        extensions: &["html", "htm"],
        line_comment: "<!--",
        multi_line: Some(("<!--", "-->")),
    },
    Language {
        name: "CSS",
        extensions: &["css"],
        line_comment: "/*",
        multi_line: Some(("/*", "*/")),
    },
    Language {
        name: "Markdown",
        extensions: &["md"],
        line_comment: "",
        multi_line: None,
    },
];

#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct FileStats {
    pub files: usize,
    pub total: usize,
    pub code: usize,
    pub comment: usize,
    pub blank: usize,
}

impl FileStats {
    pub fn add(&mut self, other: &FileStats) {
        self.files += other.files;
        self.total += other.total;
        self.code += other.code;
        self.comment += other.comment;
        self.blank += other.blank;
    }
}

pub fn detect_language(path: &Path) -> Option<&'static Language> {
    let ext = path.extension()?.to_str()?;
    LANGUAGES.iter().find(|lang| lang.extensions.contains(&ext))
}

pub fn analyze_file(path: &Path, lang: &Language) -> Result<FileStats, std::io::Error> {
    log::debug!("Analyzing file: {:?}", path);
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut stats = FileStats::default();
    stats.files = 1;
    let mut in_multiline = false;

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                log::warn!("Failed to read line in {:?}: {}", path, e);
                break;
            }
        };

        stats.total += 1;
        let trimmed = line.trim();

        if trimmed.is_empty() {
            if in_multiline {
                stats.comment += 1;
            } else {
                stats.blank += 1;
            }
            continue;
        }

        let mut has_code = false;
        let mut has_comment = false;
        let mut current_pos = 0;
        let line_chars: Vec<char> = line.chars().collect();

        while current_pos < line_chars.len() {
            let slice: String = line_chars[current_pos..].iter().collect();
            let slice_trimmed = slice.trim();

            if slice_trimmed.is_empty() {
                break;
            }

            if in_multiline {
                if let Some((_, end)) = lang.multi_line {
                    if slice.starts_with(end) {
                        in_multiline = false;
                        has_comment = true;
                        current_pos += end.chars().count();
                        continue;
                    }
                }
                has_comment = true;
                current_pos += 1;
            } else {
                // Check for single line comment
                if !lang.line_comment.is_empty()
                    && slice.trim_start().starts_with(lang.line_comment)
                {
                    has_comment = true;
                    break; // Rest of line is comment
                }

                // Check for multi-line start
                if let Some((start, _)) = lang.multi_line {
                    if slice.starts_with(start) {
                        in_multiline = true;
                        has_comment = true;
                        current_pos += start.chars().count();
                        continue;
                    }
                }

                // If it's not a comment start and not inside a comment, it's code
                if !line_chars[current_pos].is_whitespace() {
                    has_code = true;
                }
                current_pos += 1;
            }
        }

        if has_code {
            stats.code += 1;
        } else if has_comment {
            stats.comment += 1;
        } else {
            stats.blank += 1;
        }
    }

    Ok(stats)
}
