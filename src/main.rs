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

    /// Show detailed analytics (Pure Code, Mixed, Density)
    #[arg(long)]
    detailed: bool,

    /// Follow symbolic links
    #[arg(long)]
    follow_links: bool,

    /// Use human-readable numbers (e.g. 1.2M, 19.3K)
    #[arg(long, short = 'H')]
    human: bool,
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
    Mixed,
    Blanks,
    Density,
    Low,
    High,
}

fn main() {
    env_logger::init();
    let args = Args::parse();

    let start_time = Instant::now();
    log::info!("Starting scan...");

    let (tx, rx) = std::sync::mpsc::channel();
    let exclude_list_clone = args.exclude.clone();

    let mut walk_builder = WalkBuilder::new(&args.path);
    walk_builder.follow_links(args.follow_links);

    walk_builder.build_parallel().run(|| {
        let tx = tx.clone();
        let exclude_list = exclude_list_clone.clone();
        Box::new(move |result| {
            match result {
                Ok(entry) => {
                    if let Some(name) = entry.file_name().to_str() {
                        if exclude_list.iter().any(|ex| name == ex || entry.path().to_string_lossy().contains(ex)) {
                            return ignore::WalkState::Continue;
                        }
                    }
                    if entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                        if let Ok(metadata) = entry.metadata() {
                            let _ = tx.send((metadata.len(), entry.path().to_path_buf()));
                        }
                    }
                }
                Err(err) => log::warn!("Skipping entry: {}", err),
            }
            ignore::WalkState::Continue
        })
    });

    drop(tx); // Close original tx so rx can finish

    let mut size_map: std::collections::HashMap<u64, Vec<PathBuf>> = std::collections::HashMap::new();
    for (size, path) in rx {
        size_map.entry(size).or_default().push(path);
    }

    // Lazy deduplication: only hash files with the same size
    let (entries, ignored_duplicates): (Vec<Vec<PathBuf>>, Vec<usize>) = size_map
        .into_par_iter()
        .map(|(_size, paths)| {
            let mut local_entries = Vec::new();
            let mut local_ignored = 0;
            if paths.len() == 1 {
                local_entries.push(paths[0].clone());
            } else {
                let mut seen_hashes = std::collections::HashSet::new();
                for path in paths {
                    if let Ok(content) = std::fs::read(&path) {
                        let hash = xxhash_rust::xxh3::xxh3_64(&content);
                        if seen_hashes.insert(hash) {
                            local_entries.push(path);
                        } else {
                            local_ignored += 1;
                        }
                    } else {
                        log::warn!("Could not read file for hashing: {:?}", path);
                    }
                }
            }
            (local_entries, local_ignored)
        })
        .unzip();

    let entries: Vec<PathBuf> = entries.into_iter().flatten().collect();
    let ignored_duplicates: usize = ignored_duplicates.into_iter().sum();

    let results: BTreeMap<String, FileStats> = entries
        .into_par_iter()
        .filter_map(|path| {
            let filename = path.file_name()?.to_str()?;
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let (_, rules) = get_language_info(filename, ext)?;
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
            render_table(&results, args.sort, args.detailed, args.human);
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

fn format_human(num: usize, human: bool) -> String {
    if !human {
        return num.to_string();
    }
    if num >= 1_000_000 {
        format!("{:.1}M", num as f64 / 1_000_000.0)
    } else if num >= 1_000 {
        format!("{:.1}K", num as f64 / 1_000.0)
    } else {
        num.to_string()
    }
}

fn calculate_density(stats: &FileStats) -> f64 {
    let logic_lines = stats.pure_code + stats.mixed;
    if logic_lines == 0 {
        return 0.0;
    }
    (logic_lines as f64 - stats.low_load as f64) / logic_lines as f64 * 100.0
}

fn get_sorted_rows(results: &BTreeMap<String, FileStats>, sort_col: SortColumn) -> Vec<(String, FileStats)> {
    let mut rows: Vec<(String, FileStats)> = results.iter().map(|(k, v)| (k.clone(), *v)).collect();
    rows.sort_by(|(a_name, a_stats), (b_name, b_stats)| match sort_col {
        SortColumn::Language => a_name.cmp(b_name),
        SortColumn::Files => b_stats.files.cmp(&a_stats.files),
        SortColumn::Total => b_stats.total.cmp(&a_stats.total),
        SortColumn::Code => (b_stats.pure_code + b_stats.mixed).cmp(&(a_stats.pure_code + a_stats.mixed)),
        SortColumn::Comments => b_stats.pure_comment.cmp(&a_stats.pure_comment),
        SortColumn::Mixed => b_stats.mixed.cmp(&a_stats.mixed),
        SortColumn::Blanks => b_stats.blank.cmp(&a_stats.blank),
        SortColumn::Density => calculate_density(b_stats).partial_cmp(&calculate_density(a_stats)).unwrap(),
        SortColumn::Low => b_stats.low_load.cmp(&a_stats.low_load),
        SortColumn::High => b_stats.high_load.cmp(&a_stats.high_load),
    });
    rows
}

fn render_table(results: &BTreeMap<String, FileStats>, sort_col: SortColumn, detailed: bool, human: bool) {
    let mut table = Table::new();
    table.load_preset(UTF8_FULL);
    
    let mut header = vec![
        Cell::new("Language").fg(Color::Cyan),
        Cell::new("Files").fg(Color::Green),
        Cell::new("Lines").fg(Color::Green),
    ];

    if detailed {
        header.push(Cell::new("Code (Pure)").fg(Color::Green));
        header.push(Cell::new("Mixed").fg(Color::Yellow));
    } else {
        header.push(Cell::new("Code").fg(Color::Green));
    }

    header.push(Cell::new("Comments").fg(Color::Green));
    header.push(Cell::new("Blank").fg(Color::Green));

    if detailed {
        header.push(Cell::new("Density %").fg(Color::Magenta));
    }
    table.set_header(header);

    let rows = get_sorted_rows(results, sort_col);
    let mut total_stats = FileStats::default();

    for (lang, stats) in rows {
        total_stats.add(&stats);
        let mut row = vec![
            Cell::new(lang),
            Cell::new(format_human(stats.files, human)).set_alignment(comfy_table::CellAlignment::Right),
            Cell::new(format_human(stats.total, human)).set_alignment(comfy_table::CellAlignment::Right),
        ];

        if detailed {
            row.push(Cell::new(format_human(stats.pure_code, human)).set_alignment(comfy_table::CellAlignment::Right));
            row.push(Cell::new(format_human(stats.mixed, human)).set_alignment(comfy_table::CellAlignment::Right));
        } else {
            row.push(Cell::new(format_human(stats.pure_code + stats.mixed, human)).set_alignment(comfy_table::CellAlignment::Right));
        }

        row.push(Cell::new(format_human(stats.pure_comment, human)).set_alignment(comfy_table::CellAlignment::Right));
        row.push(Cell::new(format_human(stats.blank, human)).set_alignment(comfy_table::CellAlignment::Right));

        if detailed {
            row.push(Cell::new(format!("{:.1}%", calculate_density(&stats))).set_alignment(comfy_table::CellAlignment::Right));
        }
        table.add_row(row);
    }

    let mut footer = vec![
        Cell::new("Total").fg(Color::Yellow),
        Cell::new(format_human(total_stats.files, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right),
        Cell::new(format_human(total_stats.total, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right),
    ];

    if detailed {
        footer.push(Cell::new(format_human(total_stats.pure_code, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right));
        footer.push(Cell::new(format_human(total_stats.mixed, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right));
    } else {
        footer.push(Cell::new(format_human(total_stats.pure_code + total_stats.mixed, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right));
    }

    footer.push(Cell::new(format_human(total_stats.pure_comment, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right));
    footer.push(Cell::new(format_human(total_stats.blank, human)).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right));

    if detailed {
        footer.push(Cell::new(format!("{:.1}%", calculate_density(&total_stats))).fg(Color::Yellow).set_alignment(comfy_table::CellAlignment::Right));
    }
    table.add_row(footer);

    println!("{}", table);
}

fn render_markdown(results: &BTreeMap<String, FileStats>, sort_col: SortColumn, detailed: bool) {
    let mut header = if detailed {
        String::from("| Language | Files | Lines | Code (Pure) | Mixed | Comments | Blank | Density % |")
    } else {
        String::from("| Language | Files | Lines | Code | Comments | Blank |")
    };
    
    let mut sep = if detailed {
        String::from("| --- | --- | --- | --- | --- | --- | --- | --- |")
    } else {
        String::from("| --- | --- | --- | --- | --- | --- |")
    };

    println!("{}", header);
    println!("{}", sep);

    let rows = get_sorted_rows(results, sort_col);
    let mut total_stats = FileStats::default();

    for (lang, stats) in rows {
        total_stats.add(&stats);
        let mut row = if detailed {
            format!("| {} | {} | {} | {} | {} | {} | {} | {:.1}% |",
                lang, stats.files, stats.total, stats.pure_code, stats.mixed, stats.pure_comment, stats.blank, calculate_density(&stats))
        } else {
            format!("| {} | {} | {} | {} | {} | {} |",
                lang, stats.files, stats.total, stats.pure_code + stats.mixed, stats.pure_comment, stats.blank)
        };
        println!("{}", row);
    }

    let mut footer = if detailed {
        format!("| **Total** | **{}** | **{}** | **{}** | **{}** | **{}** | **{}** | **{:.1}%** |",
            total_stats.files, total_stats.total, total_stats.pure_code, total_stats.mixed, total_stats.pure_comment, total_stats.blank, calculate_density(&total_stats))
    } else {
        format!("| **Total** | **{}** | **{}** | **{}** | **{}** | **{}** |",
            total_stats.files, total_stats.total, total_stats.pure_code + total_stats.mixed, total_stats.pure_comment, total_stats.blank)
    };
    println!("{}", footer);
}

fn render_json(results: &BTreeMap<String, FileStats>) {
    println!("{{");
    for (i, (lang, stats)) in results.iter().enumerate() {
        print!("  \"{}\": {{", lang);
        print!("\"files\": {}, ", stats.files);
        print!("\"total\": {}, ", stats.total);
        print!("\"pure_code\": {}, ", stats.pure_code);
        print!("\"pure_comment\": {}, ", stats.pure_comment);
        print!("\"mixed\": {}, ", stats.mixed);
        print!("\"blank\": {}, ", stats.blank);
        print!("\"low_load\": {}, ", stats.low_load);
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
        println!("  pure_code: {}", stats.pure_code);
        println!("  pure_comment: {}", stats.pure_comment);
        println!("  mixed: {}", stats.mixed);
        println!("  blank: {}", stats.blank);
        println!("  low_load: {}", stats.low_load);
        println!("  high_load: {}", stats.high_load);
    }
}

fn render_csv(results: &BTreeMap<String, FileStats>, detailed: bool) {
    let mut header = if detailed {
        String::from("Language,Files,Lines,PureCode,Mixed,Comments,Blank,Density")
    } else {
        String::from("Language,Files,Lines,Code,Comments,Blank")
    };
    println!("{}", header);
    
    for (lang, stats) in results {
        let mut row = if detailed {
            format!("{},{},{},{},{},{},{},{}",
                lang, stats.files, stats.total, stats.pure_code, stats.mixed, stats.pure_comment, stats.blank, calculate_density(stats))
        } else {
            format!("{},{},{},{},{},{}",
                lang, stats.files, stats.total, stats.pure_code + stats.mixed, stats.pure_comment, stats.blank)
        };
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
