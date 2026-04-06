use clap::Parser;
use ignore::WalkBuilder;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to the directory to scan
    #[arg(default_value = ".")]
    path: PathBuf,
}

struct Language {
    name: &'static str,
    extensions: &'static [&'static str],
    _line_comment: &'static str,
}

const LANGUAGES: &[Language] = &[
    Language {
        name: "Rust",
        extensions: &["rs"],
        _line_comment: "//",
    },
    Language {
        name: "Python",
        extensions: &["py"],
        _line_comment: "#",
    },
    Language {
        name: "JavaScript",
        extensions: &["js", "jsx"],
        _line_comment: "//",
    },
    Language {
        name: "TypeScript",
        extensions: &["ts", "tsx"],
        _line_comment: "//",
    },
    Language {
        name: "HTML",
        extensions: &["html", "htm"],
        _line_comment: "<!--",
    },
    Language {
        name: "CSS",
        extensions: &["css"],
        _line_comment: "/*",
    },
];

struct FileStats {
    total_lines: usize,
    empty_lines: usize,
}

fn detect_language(path: &Path) -> Option<&Language> {
    let ext = path.extension()?.to_str()?;
    LANGUAGES
        .iter()
        .find(|lang| lang.extensions.contains(&ext))
}

fn analyze_file(path: &Path) -> Result<FileStats, std::io::Error> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut total_lines = 0;
    let mut empty_lines = 0;

    for line in reader.lines() {
        let line = line?;
        total_lines += 1;
        if line.trim().is_empty() {
            empty_lines += 1;
        }
    }

    Ok(FileStats {
        total_lines,
        empty_lines,
    })
}

fn main() {
    let args = Args::parse();

    println!("Scanning directory: {:?}", args.path);

    for result in WalkBuilder::new(args.path).build() {
        match result {
            Ok(entry) => {
                let path = entry.path();
                if let Some(file_type) = entry.file_type() {
                    if file_type.is_file() {
                        if let Some(lang) = detect_language(path) {
                            match analyze_file(path) {
                                Ok(stats) => {
                                    println!(
                                        "{:<15} | {:<10} | L: {:>4} | E: {:>4} | {}",
                                        lang.name,
                                        "", // Placeholder for future use
                                        stats.total_lines,
                                        stats.empty_lines,
                                        path.display()
                                    );
                                }
                                Err(err) => eprintln!("Error reading {:?}: {}", path, err),
                            }
                        }
                    }
                }
            }
            Err(err) => eprintln!("Error: {}", err),
        }
    }
}
