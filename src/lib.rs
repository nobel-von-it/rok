use std::path::Path;
use memchr::memchr;

// Include the generated code
include!(concat!(env!("OUT_DIR"), "/languages_generated.rs"));

#[derive(Debug, PartialEq, Eq)]
pub enum LineCategory {
    Blank,
    PureCode,
    PureComment,
    Mixed,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct FileStats {
    pub files: usize,
    pub total: usize,
    pub pure_code: usize,
    pub pure_comment: usize,
    pub mixed: usize,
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
        self.pure_code += other.pure_code;
        self.pure_comment += other.pure_comment;
        self.mixed += other.mixed;
        self.blank += other.blank;
        self.low_load += other.low_load;
        self.medium_load += other.medium_load;
        self.high_load += other.high_load;
        self.inline_comments += other.inline_comments;
        self.block_comments += other.block_comments;
        self.doc_comments += other.doc_comments;
    }
}

pub fn analyze_file(path: &Path, rules: &LanguageRules) -> Result<FileStats, std::io::Error> {
    let content = std::fs::read(path)?;
    let mut stats = FileStats::default();
    stats.files = 1;

    let mut pos = 0;
    let mut line_start = 0;
    let mut in_multiline = false;
    let mut in_doc_block = false;

    while pos < content.len() {
        // Find end of line
        let line_end = memchr(b'\n', &content[pos..]).map(|p| pos + p).unwrap_or(content.len());
        let mut line = &content[pos..line_end];
        
        // Handle carriage return if present
        if line.ends_with(b"\r") {
            line = &line[..line.len()-1];
        }

        stats.total += 1;
        let trimmed = trim_bytes(line);

        if trimmed.is_empty() {
            if in_multiline {
                if in_doc_block { stats.doc_comments += 1; } else { stats.block_comments += 1; }
                stats.pure_comment += 1;
            } else {
                stats.blank += 1;
            }
            pos = line_end + 1;
            continue;
        }

        let mut has_code = false;
        let mut has_comment = false;
        let mut is_doc_comment = false;
        let mut in_string = false;
        let mut string_quote = b'"';
        let mut is_escaped = false;
        
        let mut i = 0;
        while i < line.len() {
            let b = line[i];

            if in_multiline {
                // Check if multiline ends here
                let mut found_end = false;
                for (_, end) in rules.multi_line {
                    if line[i..].starts_with(end.as_bytes()) {
                        in_multiline = false;
                        in_doc_block = false;
                        has_comment = true;
                        i += end.len();
                        found_end = true;
                        break;
                    }
                }
                if found_end { continue; }
                has_comment = true;
                i += 1;
            } else if in_string {
                if is_escaped {
                    is_escaped = false;
                } else if b == b'\\' {
                    is_escaped = true;
                } else if b == string_quote {
                    in_string = false;
                }
                has_code = true;
                i += 1;
            } else {
                // Skip whitespace
                if b.is_ascii_whitespace() {
                    i += 1;
                    continue;
                }

                // Check for strings
                if b == b'"' || b == b'\'' {
                    in_string = true;
                    string_quote = b;
                    has_code = true;
                    i += 1;
                    continue;
                }

                // Check for line comments
                let mut found_line = false;
                for lc in rules.line_comments {
                    if line[i..].starts_with(lc.as_bytes()) {
                        has_comment = true;
                        if rules.doc_prefixes.iter().any(|p| line[i..].starts_with(p.as_bytes())) {
                            is_doc_comment = true;
                        }
                        found_line = true;
                        break;
                    }
                }
                if found_line { break; } // Line comment ends processing for this line

                // Check for multi-line start
                let mut found_ml_start = false;
                for (start, _) in rules.multi_line {
                    if line[i..].starts_with(start.as_bytes()) {
                        in_multiline = true;
                        if rules.doc_prefixes.iter().any(|p| line[i..].starts_with(p.as_bytes())) {
                            in_doc_block = true;
                        }
                        has_comment = true;
                        i += start.len();
                        found_ml_start = true;
                        break;
                    }
                }
                if found_ml_start { continue; }

                has_code = true;
                i += 1;
            }
        }

        // Final counts for the line
        let category = if has_code {
            if has_comment {
                LineCategory::Mixed
            } else {
                LineCategory::PureCode
            }
        } else if has_comment {
            LineCategory::PureComment
        } else {
            LineCategory::Blank
        };

        match category {
            LineCategory::PureCode => stats.pure_code += 1,
            LineCategory::PureComment => {
                stats.pure_comment += 1;
                if in_multiline || in_doc_block {
                    if in_doc_block { stats.doc_comments += 1; } else { stats.block_comments += 1; }
                } else if is_doc_comment {
                    stats.doc_comments += 1;
                }
            }
            LineCategory::Mixed => {
                stats.mixed += 1;
                stats.inline_comments += 1;
            }
            LineCategory::Blank => stats.blank += 1,
        }

        if has_code {
            // Basic load analytics (simplified for speed)
            if is_low_load(trimmed) {
                stats.low_load += 1;
            } else {
                stats.high_load += 1; 
            }
        }

        pos = line_end + 1;
    }

    Ok(stats)
}

fn trim_bytes(b: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < b.len() && b[start].is_ascii_whitespace() {
        start += 1;
    }
    let mut end = b.len();
    while end > start && b[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    &b[start..end]
}

fn is_low_load(trimmed: &[u8]) -> bool {
    trimmed.iter().all(|&b| b.is_ascii_whitespace() || b"{}[]()".contains(&b))
}
