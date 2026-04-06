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

    /// Show detailed analytics (inline/block/doc comments, load breakdown)
    #[arg(long)]
    detailed: bool,

    /// Follow symbolic links
    #[arg(long)]
    follow_links: bool,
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

    let start_time = Instant::now();
    log::info!("Starting scan...");

    let mut walk_builder = WalkBuilder::new(&args.path);
    walk_builder.follow_links(args.follow_links);
    let exclude_list = args.exclude.clone();

    let mut size_map: std::collections::HashMap<u64, Vec<PathBuf>> = std::collections::HashMap::new();
    let mut entries: Vec<PathBuf> = Vec::new();
    let mut ignored_duplicates = 0;

    for result in walk_builder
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
    {
        match result {
            Ok(entry) => {
                if entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                    if let Ok(metadata) = entry.metadata() {
                        let size = metadata.len();
                        size_map.entry(size).or_default().push(entry.path().to_path_buf());
                    }
                }
            }
            Err(err) => log::warn!("Skipping entry: {}", err),
        }
    }

    // Lazy deduplication: only hash files with the same size
    for (_size, paths) in size_map {
        if paths.len() == 1 {
            entries.push(paths[0].clone());
        } else {
            let mut seen_hashes = std::collections::HashSet::new();
            for path in paths {
                if let Ok(content) = std::fs::read(&path) {
                    let hash = xxhash_rust::xxh3::xxh3_64(&content);
                    if seen_hashes.insert(hash) {
                        entries.push(path);
                    } else {
                        ignored_duplicates += 1;
                    }
                } else {
                    // If we can't read it, skip it
                    log::warn!("Could not read file for hashing: {:?}", path);
                }
            }
        }
    }

    let results: BTreeMap<String, FileStats> = entries
        .into_par_iter()
        .filter_map(|path| {
            let ext = path.extension()?.to_str()?;
            let (_, rules) = get_language_info(ext)?;
            match analyze_file(&path, &rules) {
                Ok(stats) => Some((rules.name.to_string(), stats)),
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
            render_metrics(&results, duration, ignored_duplicates);
            render_table(&results, args.sort, args.detailed);
        }
        OutputFormat::Md => {
            render_markdown(&results, args.sort, args.detailed);
        }
        OutputFormat::Json => {
            render_json(&results);
        }
        OutputFormat::Yaml => {
            render_yaml(&results);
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

fn render_json(results: &BTreeMap<String, FileStats>) {
    println!("{{");
    for (i, (lang, stats)) in results.iter().enumerate() {
        print!("  \"{}\": {{", lang);
        print!("\"files\": {}, ", stats.files);
        print!("\"total\": {}, ", stats.total);
        print!("\"code\": {}, ", stats.code);
        print!("\"comment\": {}, ", stats.comment);
        print!("\"blank\": {}, ", stats.blank);
        print!("\"low_load\": {}, ", stats.low_load);
        print!("\"medium_load\": {}, ", stats.medium_load);
        print!("\"high_load\": {}, ", stats.high_load);
        print!("\"inline\": {}, ", stats.inline_comments);
        print!("\"block\": {}, ", stats.block_comments);
        print!("\"doc\": {}", stats.doc_comments);
        print!("}}");
        if i < results.len() - 1 {
            println!(",");
        } else {
            println!("");
        }
    }
    println!("}}");
}

fn render_yaml(results: &BTreeMap<String, FileStats>) {
    for (lang, stats) in results {
        println!("{}:", lang);
        println!("  files: {}", stats.files);
        println!("  total: {}", stats.total);
        println!("  code: {}", stats.code);
        println!("  comment: {}", stats.comment);
        println!("  blank: {}", stats.blank);
        println!("  low_load: {}", stats.low_load);
        println!("  medium_load: {}", stats.medium_load);
        println!("  high_load: {}", stats.high_load);
        println!("  inline: {}", stats.inline_comments);
        println!("  block: {}", stats.block_comments);
        println!("  doc: {}", stats.doc_comments);
    }
}

fn render_csv(results: &BTreeMap<String, FileStats>, detailed: bool) {
    let mut header = String::from("Language,Files,Lines,Code,Comments");
    if detailed {
        header.push_str(",Inline,Block,Doc");
    }
    header.push_str(",Blank");
    if detailed {
        header.push_str(",LowLoad,HighLoad");
    }
    header.push_str(",Density");
    println!("{}", header);
    
    for (lang, stats) in results {
        let mut row = format!("{},{},{},{},{}",
            lang, stats.files, stats.total, stats.code, stats.comment);
        if detailed {
            row.push_str(&format!(",{},{},{}", stats.inline_comments, stats.block_comments, stats.doc_comments));
        }
        row.push_str(&format!(",{}", stats.blank));
        if detailed {
            row.push_str(&format!(",{},{}", stats.low_load, stats.high_load));
        }
        row.push_str(&format!(",{}", calculate_density(stats)));
        println!("{}", row);
    }
}

fn render_metrics(results: &BTreeMap<String, FileStats>, duration: std::time::Duration, ignored_duplicates: usize) {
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
    println!("  Time elapsed:   {:.3?}", duration);
    println!("  Files ignored:  {} (duplicates)", ignored_duplicates);
    println!("  Files/sec:      {:.2}", files_per_sec);
    println!("  Lines/sec:      {:.2}", lines_per_sec);
}
