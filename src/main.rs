use clap::{Parser, ValueEnum};
use comfy_table::presets::UTF8_FULL;
use comfy_table::{Cell, Color, Table};
use ignore::WalkBuilder;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to the directory to scan
    #[arg(default_value = ".")]
    path: PathBuf,

    /// Output results in JSON format
    #[arg(long)]
    json: bool,

    /// Comma-separated list of directories/files to exclude
    #[arg(long, value_delimiter = ',')]
    exclude: Vec<String>,

    /// Column to sort by
    #[arg(long, value_enum, default_value_t = SortColumn::Code)]
    sort: SortColumn,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    Language,
    Files,
    Total,
    Code,
    Comments,
    Blanks,
}

#[derive(Debug, Clone)]
struct Language {
    name: &'static str,
    extensions: &'static [&'static str],
    line_comment: &'static str,
    multi_line: Option<(&'static str, &'static str)>,
}

const LANGUAGES: &[Language] = &[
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
struct FileStats {
    files: usize,
    total: usize,
    code: usize,
    comment: usize,
    blank: usize,
}

impl FileStats {
    fn add(&mut self, other: &FileStats) {
        self.files += other.files;
        self.total += other.total;
        self.code += other.code;
        self.comment += other.comment;
        self.blank += other.blank;
    }
}

fn detect_language(path: &Path) -> Option<&Language> {
    let ext = path.extension()?.to_str()?;
    LANGUAGES.iter().find(|lang| lang.extensions.contains(&ext))
}

fn analyze_file(path: &Path, lang: &Language) -> Result<FileStats, std::io::Error> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut stats = FileStats::default();
    stats.files = 1;
    let mut in_multiline = false;

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("Warning: Failed to read line in {:?}: {}", path, e);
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
                if !lang.line_comment.is_empty() && slice.trim_start().starts_with(lang.line_comment) {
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

fn main() {
    let args = Args::parse();

    let mut walk_builder = WalkBuilder::new(&args.path);
    let exclude_list = args.exclude.clone();

    let entries: Vec<PathBuf> = walk_builder
        .filter_entry(move |entry| {
            if let Some(name) = entry.file_name().to_str() {
                !exclude_list.iter().any(|ex| name == ex || entry.path().to_string_lossy().contains(ex))
            } else {
                true
            }
        })
        .build()
        .filter_map(|res| match res {
            Ok(entry) => {
                if entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                    Some(entry.path().to_path_buf())
                } else {
                    None
                }
            }
            Err(err) => {
                eprintln!("Warning: Skipping entry: {}", err);
                None
            }
        })
        .collect();

    let results: BTreeMap<String, FileStats> = entries
        .into_par_iter()
        .filter_map(|path| {
            let lang = detect_language(&path)?;
            match analyze_file(&path, lang) {
                Ok(stats) => Some((lang.name.to_string(), stats)),
                Err(err) => {
                    eprintln!("Warning: Skipping file {:?}: {}", path, err);
                    None
                }
            }
        })
        .fold(BTreeMap::<String, FileStats>::new, |mut acc, (name, stats)| {
            acc.entry(name).or_default().add(&stats);
            acc
        })
        .reduce(BTreeMap::<String, FileStats>::new, |mut acc1, acc2| {
            for (lang, stats) in acc2 {
                acc1.entry(lang).or_default().add(&stats);
            }
            acc1
        });

    if args.json {
        if let Ok(json) = serde_json::to_string_pretty(&results) {
            println!("{}", json);
        }
    } else {
        render_table(results, args.sort);
    }
}

fn render_table(results: BTreeMap<String, FileStats>, sort_col: SortColumn) {
    let mut table = Table::new();
    table.load_preset(UTF8_FULL);
    table.set_header(vec![
        Cell::new("Language").fg(Color::Cyan),
        Cell::new("Files").fg(Color::Green),
        Cell::new("Lines").fg(Color::Green),
        Cell::new("Code").fg(Color::Green),
        Cell::new("Comments").fg(Color::Green),
        Cell::new("Blank").fg(Color::Green),
    ]);

    let mut rows: Vec<(String, FileStats)> = results.into_iter().collect();

    // Sort rows
    rows.sort_by(|(a_name, a_stats), (b_name, b_stats)| {
        match sort_col {
            SortColumn::Language => a_name.cmp(b_name),
            SortColumn::Files => b_stats.files.cmp(&a_stats.files),
            SortColumn::Total => b_stats.total.cmp(&a_stats.total),
            SortColumn::Code => b_stats.code.cmp(&a_stats.code),
            SortColumn::Comments => b_stats.comment.cmp(&a_stats.comment),
            SortColumn::Blanks => b_stats.blank.cmp(&a_stats.blank),
        }
    });

    let mut total_stats = FileStats::default();

    for (lang, stats) in rows {
        total_stats.add(&stats);
        table.add_row(vec![
            Cell::new(lang),
            Cell::new(stats.files.to_string()),
            Cell::new(stats.total.to_string()),
            Cell::new(stats.code.to_string()),
            Cell::new(stats.comment.to_string()),
            Cell::new(stats.blank.to_string()),
        ]);
    }

    // Add footer
    table.add_row(vec![
        Cell::new("Total").fg(Color::Yellow),
        Cell::new(total_stats.files.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.total.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.code.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.comment.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.blank.to_string()).fg(Color::Yellow),
    ]);

    println!("{}", table);
}
