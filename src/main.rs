use clap::Parser;
use ignore::WalkBuilder;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to the directory to scan
    #[arg(default_value = ".")]
    path: PathBuf,
}

fn main() {
    let args = Args::parse();

    println!("Scanning directory: {:?}", args.path);

    for result in WalkBuilder::new(args.path).build() {
        match result {
            Ok(entry) => {
                if let Some(file_type) = entry.file_type() {
                    if file_type.is_file() {
                        println!("{}", entry.path().display());
                    }
                }
            }
            Err(err) => eprintln!("Error: {}", err),
        }
    }
}
