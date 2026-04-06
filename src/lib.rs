use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Language {
    pub name: String,
    pub extensions: Vec<String>,
    pub line_comment: String,
    pub multi_line: Option<(String, String)>,
}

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

pub fn detect_language(path: &Path, languages: &[Language]) -> Option<Language> {
    let ext = path.extension()?.to_str()?;
    languages.iter().find(|lang| lang.extensions.iter().any(|e| e == ext)).cloned()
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
        let mut in_string = false;
        let mut string_quote = '"';
        let mut is_escaped = false;
        let mut current_pos = 0;
        let line_chars: Vec<char> = line.chars().collect();

        while current_pos < line_chars.len() {
            let slice: String = line_chars[current_pos..].iter().collect();
            let c = line_chars[current_pos];

            if in_multiline {
                if let Some((_, ref end)) = lang.multi_line {
                    if slice.starts_with(end) {
                        in_multiline = false;
                        has_comment = true;
                        current_pos += end.chars().count();
                        continue;
                    }
                }
                has_comment = true;
                current_pos += 1;
            } else if in_string {
                if is_escaped {
                    is_escaped = false;
                } else if c == '\\' {
                    is_escaped = true;
                } else if c == string_quote {
                    in_string = false;
                }
                has_code = true;
                current_pos += 1;
            } else {
                // Check if it's a string start
                if c == '"' || c == '\'' {
                    in_string = true;
                    string_quote = c;
                    has_code = true;
                    current_pos += 1;
                    continue;
                }

                // Check for single line comment
                if !lang.line_comment.is_empty() && slice.trim_start().starts_with(&lang.line_comment) {
                    has_comment = true;
                    break; // Rest of line is comment
                }

                // Check for multi-line start
                if let Some((ref start, _)) = lang.multi_line {
                    if slice.starts_with(start) {
                        in_multiline = true;
                        has_comment = true;
                        current_pos += start.chars().count();
                        continue;
                    }
                }

                // If not in anything, it's code
                if !c.is_whitespace() {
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

pub fn load_languages(external_path: Option<&Path>) -> Vec<Language> {
    let embedded_json = include_str!("../languages.json");
    let mut languages: Vec<Language> = serde_json::from_str(embedded_json).unwrap_or_else(|e| {
        log::error!("Failed to parse embedded languages: {}", e);
        Vec::new()
    });

    if let Some(path) = external_path {
        if let Ok(file) = File::open(path) {
            let reader = BufReader::new(file);
            let external_languages: Result<Vec<Language>, _> = serde_json::from_reader(reader);
            match external_languages {
                Ok(mut ext_langs) => {
                    log::info!("Loaded {} languages from {:?}", ext_langs.len(), path);
                    languages.append(&mut ext_langs);
                }
                Err(err) => {
                    log::warn!("Failed to parse external language database: {}", err);
                }
            }
        }
    }

    languages
}
