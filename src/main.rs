use clap::{Parser, ValueEnum};
use comfy_table::presets::UTF8_FULL;
use comfy_table::{Cell, Color, Table};
use ignore::WalkBuilder;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use rok::*;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to the directory to scan
    #[arg(default_value = ".")]
    path: PathBuf,

    /// Output format
    #[arg(long, short, value_enum, default_value_t = OutputFormat::Table)]
    format: OutputFormat,

    /// Comma-separated list of directories/files to exclude
    #[arg(long, value_delimiter = ',')]
    exclude: Vec<String>,

    /// Column to sort by
    #[arg(long, value_enum, default_value_t = SortColumn::Code)]
    sort: SortColumn,

    /// Path to a custom languages.json file
    #[arg(long)]
    languages: Option<PathBuf>,

    /// Show detailed analytics (inline/block/doc comments, load breakdown)
    #[arg(long)]
    detailed: bool,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Table,
    Md,
    Json,
    Yaml,
    Csv,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    Language,
    Files,
    Total,
    Code,
    Comments,
    Blanks,
    Density,
    Inline,
    Block,
    Doc,
    Low,
    High,
}

fn main() {
    env_logger::init();
    let args = Args::parse();

    let languages = load_languages(args.languages.as_deref());

    let start_time = Instant::now();
    log::info!("Starting scan... Found {} languages.", languages.len());

    let mut walk_builder = WalkBuilder::new(&args.path);
    let exclude_list = args.exclude.clone();

    let entries: Vec<PathBuf> = walk_builder
        .filter_entry(move |entry| {
            if let Some(name) = entry.file_name().to_str() {
                !exclude_list
                    .iter()
                    .any(|ex| name == ex || entry.path().to_string_lossy().contains(ex))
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
                log::warn!("Skipping entry: {}", err);
                None
            }
        })
        .collect();

    let results: BTreeMap<String, FileStats> = entries
        .into_par_iter()
        .filter_map(|path| {
            let lang = detect_language(&path, &languages)?;
            match analyze_file(&path, &lang) {
                Ok(stats) => Some((lang.name.clone(), stats)),
                Err(err) => {
                    log::warn!("Skipping file {:?}: {}", path, err);
                    None
                }
            }
        })
        .fold(
            BTreeMap::<String, FileStats>::new,
            |mut acc, (name, stats)| {
                acc.entry(name).or_default().add(&stats);
                acc
            },
        )
        .reduce(BTreeMap::<String, FileStats>::new, |mut acc1, acc2| {
            for (lang, stats) in acc2 {
                acc1.entry(lang).or_default().add(&stats);
            }
            acc1
        });

    let duration = start_time.elapsed();
    log::info!("Scan completed in {:?}", duration);

    match args.format {
        OutputFormat::Table => {
            render_metrics(&results, duration);
            render_table(&results, args.sort, args.detailed);
        }
        OutputFormat::Md => {
            render_markdown(&results, args.sort, args.detailed);
        }
        OutputFormat::Json => {
            if let Ok(json) = serde_json::to_string_pretty(&results) {
                println!("{}", json);
            }
        }
        OutputFormat::Yaml => {
            if let Ok(yaml) = serde_yaml::to_string(&results) {
                println!("{}", yaml);
            }
        }
        OutputFormat::Csv => {
            render_csv(&results, args.detailed);
        }
    }
}

fn calculate_density(stats: &FileStats) -> f64 {
    if stats.code == 0 {
        return 0.0;
    }
    (stats.code as f64 - stats.low_load as f64) / stats.code as f64 * 100.0
}

fn get_sorted_rows(results: &BTreeMap<String, FileStats>, sort_col: SortColumn) -> Vec<(String, FileStats)> {
    let mut rows: Vec<(String, FileStats)> = results.iter().map(|(k, v)| (k.clone(), *v)).collect();
    rows.sort_by(|(a_name, a_stats), (b_name, b_stats)| match sort_col {
        SortColumn::Language => a_name.cmp(b_name),
        SortColumn::Files => b_stats.files.cmp(&a_stats.files),
        SortColumn::Total => b_stats.total.cmp(&a_stats.total),
        SortColumn::Code => b_stats.code.cmp(&a_stats.code),
        SortColumn::Comments => b_stats.comment.cmp(&a_stats.comment),
        SortColumn::Blanks => b_stats.blank.cmp(&a_stats.blank),
        SortColumn::Density => calculate_density(b_stats).partial_cmp(&calculate_density(a_stats)).unwrap(),
        SortColumn::Inline => b_stats.inline_comments.cmp(&a_stats.inline_comments),
        SortColumn::Block => b_stats.block_comments.cmp(&a_stats.block_comments),
        SortColumn::Doc => b_stats.doc_comments.cmp(&a_stats.doc_comments),
        SortColumn::Low => b_stats.low_load.cmp(&a_stats.low_load),
        SortColumn::High => b_stats.high_load.cmp(&a_stats.high_load),
    });
    rows
}

fn render_table(results: &BTreeMap<String, FileStats>, sort_col: SortColumn, detailed: bool) {
    let mut table = Table::new();
    table.load_preset(UTF8_FULL);
    
    let mut header = vec![
        Cell::new("Language").fg(Color::Cyan),
        Cell::new("Files").fg(Color::Green),
        Cell::new("Lines").fg(Color::Green),
        Cell::new("Code").fg(Color::Green),
        Cell::new("Comments").fg(Color::Green),
    ];

    if detailed {
        header.extend(vec![
            Cell::new("Inline").fg(Color::Cyan),
            Cell::new("Block").fg(Color::Cyan),
            Cell::new("Doc").fg(Color::Cyan),
        ]);
    }

    header.extend(vec![
        Cell::new("Blank").fg(Color::Green),
    ]);

    if detailed {
        header.extend(vec![
            Cell::new("Low Load").fg(Color::Blue),
            Cell::new("High Load").fg(Color::Red),
        ]);
    }

    header.push(Cell::new("Density %").fg(Color::Magenta));
    table.set_header(header);

    let rows = get_sorted_rows(results, sort_col);
    let mut total_stats = FileStats::default();

    for (lang, stats) in rows {
        total_stats.add(&stats);
        let mut row = vec![
            Cell::new(lang),
            Cell::new(stats.files.to_string()),
            Cell::new(stats.total.to_string()),
            Cell::new(stats.code.to_string()),
            Cell::new(stats.comment.to_string()),
        ];
        if detailed {
            row.extend(vec![
                Cell::new(stats.inline_comments.to_string()),
                Cell::new(stats.block_comments.to_string()),
                Cell::new(stats.doc_comments.to_string()),
            ]);
        }
        row.push(Cell::new(stats.blank.to_string()));
        if detailed {
            row.extend(vec![
                Cell::new(stats.low_load.to_string()),
                Cell::new(stats.high_load.to_string()),
            ]);
        }
        row.push(Cell::new(format!("{:.1}%", calculate_density(&stats))));
        table.add_row(row);
    }

    let mut footer = vec![
        Cell::new("Total").fg(Color::Yellow),
        Cell::new(total_stats.files.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.total.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.code.to_string()).fg(Color::Yellow),
        Cell::new(total_stats.comment.to_string()).fg(Color::Yellow),
    ];
    if detailed {
        footer.extend(vec![
            Cell::new(total_stats.inline_comments.to_string()).fg(Color::Yellow),
            Cell::new(total_stats.block_comments.to_string()).fg(Color::Yellow),
            Cell::new(total_stats.doc_comments.to_string()).fg(Color::Yellow),
        ]);
    }
    footer.push(Cell::new(total_stats.blank.to_string()).fg(Color::Yellow));
    if detailed {
        footer.extend(vec![
            Cell::new(total_stats.low_load.to_string()).fg(Color::Yellow),
            Cell::new(total_stats.high_load.to_string()).fg(Color::Yellow),
        ]);
    }
    footer.push(Cell::new(format!("{:.1}%", calculate_density(&total_stats))).fg(Color::Yellow));
    table.add_row(footer);

    println!("{}", table);
}

fn render_markdown(results: &BTreeMap<String, FileStats>, sort_col: SortColumn, detailed: bool) {
    let mut header = String::from("| Language | Files | Lines | Code | Comments |");
    let mut sep = String::from("| --- | --- | --- | --- | --- |");
    if detailed {
        header.push_str(" Inline | Block | Doc |");
        sep.push_str(" --- | --- | --- |");
    }
    header.push_str(" Blank |");
    sep.push_str(" --- |");
    if detailed {
        header.push_str(" Low Load | High Load |");
        sep.push_str(" --- | --- |");
    }
    header.push_str(" Density % |");
    sep.push_str(" --- |");

    println!("{}", header);
    println!("{}", sep);

    let rows = get_sorted_rows(results, sort_col);
    let mut total_stats = FileStats::default();

    for (lang, stats) in rows {
        total_stats.add(&stats);
        let mut row = format!("| {} | {} | {} | {} | {} |",
            lang, stats.files, stats.total, stats.code, stats.comment);
        if detailed {
            row.push_str(&format!(" {} | {} | {} |", stats.inline_comments, stats.block_comments, stats.doc_comments));
        }
        row.push_str(&format!(" {} |", stats.blank));
        if detailed {
            row.push_str(&format!(" {} | {} |", stats.low_load, stats.high_load));
        }
        row.push_str(&format!(" {:.1}% |", calculate_density(&stats)));
        println!("{}", row);
    }

    let mut footer = format!("| **Total** | **{}** | **{}** | **{}** | **{}** |",
        total_stats.files, total_stats.total, total_stats.code, total_stats.comment);
    if detailed {
        footer.push_str(&format!(" **{}** | **{}** | **{}** |", 
            total_stats.inline_comments, total_stats.block_comments, total_stats.doc_comments));
    }
    footer.push_str(&format!(" **{}** |", total_stats.blank));
    if detailed {
        footer.push_str(&format!(" **{}** | **{}** |", total_stats.low_load, total_stats.high_load));
    }
    footer.push_str(&format!(" **{:.1}%** |", calculate_density(&total_stats)));
    println!("{}", footer);
}

fn render_csv(results: &BTreeMap<String, FileStats>, detailed: bool) {
    let mut writer = csv::Writer::from_writer(std::io::stdout());
    let mut header = vec!["Language", "Files", "Lines", "Code", "Comments"];
    if detailed {
        header.extend(vec!["Inline", "Block", "Doc"]);
    }
    header.push("Blank");
    if detailed {
        header.extend(vec!["LowLoad", "HighLoad"]);
    }
    header.push("Density");
    let _ = writer.write_record(&header);
    
    for (lang, stats) in results {
        let mut row = vec![
            lang.clone(),
            stats.files.to_string(),
            stats.total.to_string(),
            stats.code.to_string(),
            stats.comment.to_string(),
        ];
        if detailed {
            row.extend(vec![
                stats.inline_comments.to_string(),
                stats.block_comments.to_string(),
                stats.doc_comments.to_string(),
            ]);
        }
        row.push(stats.blank.to_string());
        if detailed {
            row.extend(vec![
                stats.low_load.to_string(),
                stats.high_load.to_string(),
            ]);
        }
        row.push(format!("{:.1}", calculate_density(stats)));
        let _ = writer.write_record(&row);
    }
    let _ = writer.flush();
}

fn render_metrics(results: &BTreeMap<String, FileStats>, duration: std::time::Duration) {
    let mut total_files = 0;
    let mut total_lines = 0;
    for stats in results.values() {
        total_files += stats.files;
        total_lines += stats.total;
    }

    let secs = duration.as_secs_f64();
    let files_per_sec = if secs > 0.0 {
        total_files as f64 / secs
    } else {
        0.0
    };
    let lines_per_sec = if secs > 0.0 {
        total_lines as f64 / secs
    } else {
        0.0
    };

    println!("\nPerformance Metrics:");
    println!("  Time elapsed:  {:.3?}", duration);
    println!("  Files/sec:     {:.2}", files_per_sec);
    println!("  Lines/sec:     {:.2}", lines_per_sec);
}
