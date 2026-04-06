use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Language {
    pub name: String,
    pub extensions: Vec<String>,
    pub line_comment: String,
    pub multi_line: Option<(String, String)>,
    #[serde(default)]
    pub import_keywords: Vec<String>,
    #[serde(default)]
    pub control_keywords: Vec<String>,
    #[serde(default)]
    pub doc_prefixes: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct FileStats {
    pub files: usize,
    pub total: usize,
    pub code: usize,
    pub comment: usize,
    pub blank: usize,
    pub low_load: usize,
    pub medium_load: usize,
    pub high_load: usize,
    pub inline_comments: usize,
    pub block_comments: usize,
    pub doc_comments: usize,
}

impl FileStats {
    pub fn add(&mut self, other: &FileStats) {
        self.files += other.files;
        self.total += other.total;
        self.code += other.code;
        self.comment += other.comment;
        self.blank += other.blank;
        self.low_load += other.low_load;
        self.medium_load += other.medium_load;
        self.high_load += other.high_load;
        self.inline_comments += other.inline_comments;
        self.block_comments += other.block_comments;
        self.doc_comments += other.doc_comments;
    }
}

pub fn detect_language(path: &Path, languages: &[Language]) -> Option<Language> {
    let ext = path.extension()?.to_str()?;
    languages
        .iter()
        .find(|lang| lang.extensions.iter().any(|e| e == ext))
        .cloned()
}

pub fn analyze_file(path: &Path, lang: &Language) -> Result<FileStats, std::io::Error> {
    log::debug!("Analyzing file: {:?}", path);
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut stats = FileStats::default();
    stats.files = 1;
    let mut in_multiline = false;
    let mut in_doc_block = false;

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
                if in_doc_block {
                    stats.doc_comments += 1;
                } else {
                    stats.block_comments += 1;
                }
                stats.comment += 1;
            } else {
                stats.blank += 1;
            }
            continue;
        }

        let mut current_pos = 0;
        let mut in_string = false;
        let mut string_quote = '"';
        let mut is_escaped = false;
        let mut has_code = false;
        let mut has_comment = false;
        let mut is_doc_comment = false;
        let mut code_content = String::new();

        let line_chars: Vec<char> = line.chars().collect();

        while current_pos < line_chars.len() {
            let slice: String = line_chars[current_pos..].iter().collect();
            let c = line_chars[current_pos];

            if in_multiline {
                if let Some((_, ref end)) = lang.multi_line {
                    if slice.starts_with(end) {
                        in_multiline = false;
                        in_doc_block = false;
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
                if c == '"' || c == '\'' {
                    in_string = true;
                    string_quote = c;
                    has_code = true;
                    current_pos += 1;
                    continue;
                }

                // Check for single line comment start
                if !lang.line_comment.is_empty() && slice.trim_start().starts_with(&lang.line_comment) {
                    has_comment = true;
                    let trimmed_slice = slice.trim_start();
                    if lang.doc_prefixes.iter().any(|p| trimmed_slice.starts_with(p)) {
                        is_doc_comment = true;
                    }
                    break;
                }

                // Check for multi-line start
                if let Some((ref start, _)) = lang.multi_line {
                    if slice.starts_with(start) {
                        in_multiline = true;
                        if lang.doc_prefixes.iter().any(|p| slice.starts_with(p)) {
                            in_doc_block = true;
                        }
                        has_comment = true;
                        current_pos += start.chars().count();
                        continue;
                    }
                }

                if !c.is_whitespace() {
                    has_code = true;
                    code_content.push(c);
                } else {
                    code_content.push(' ');
                }
                current_pos += 1;
            }
        }

        if has_code {
            stats.code += 1;
            if has_comment {
                stats.inline_comments += 1;
                stats.comment += 1;
            }
            
            // Categorize load
            let code_only = code_content.trim();
            if code_only.chars().all(|c| c.is_whitespace() || "{}[]( )".contains(c)) {
                stats.low_load += 1;
            } else {
                let mut is_high = false;
                if code_only.chars().any(|c| "+-*/=><!&|".contains(c)) {
                    is_high = true;
                }
                if !is_high {
                    for kw in &lang.control_keywords {
                        if contains_keyword(code_only, kw) {
                            is_high = true;
                            break;
                        }
                    }
                }

                if is_high {
                    stats.high_load += 1;
                } else {
                    let mut is_medium = false;
                    for kw in &lang.import_keywords {
                        if contains_keyword(code_only, kw) {
                            is_medium = true;
                            break;
                        }
                    }
                    if is_medium {
                        stats.medium_load += 1;
                    }
                }
            }
        } else if has_comment {
            stats.comment += 1;
            if in_multiline || in_doc_block {
                 if in_doc_block {
                    stats.doc_comments += 1;
                 } else {
                    stats.block_comments += 1;
                 }
            } else {
                if is_doc_comment {
                    stats.doc_comments += 1;
                }
            }
        } else {
            stats.blank += 1;
        }
    }

    Ok(stats)
}

fn contains_keyword(line: &str, kw: &str) -> bool {
    let line = line.to_lowercase();
    let kw = kw.to_lowercase();
    
    if let Some(pos) = line.find(&kw) {
        let before = if pos > 0 { line.chars().nth(pos - 1).unwrap() } else { ' ' };
        let after = if pos + kw.len() < line.len() { line.chars().nth(pos + kw.len()).unwrap() } else { ' ' };

        if !before.is_alphanumeric() && !after.is_alphanumeric() {
            return true;
        }
    }
    false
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
