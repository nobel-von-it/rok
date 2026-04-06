use serde::Deserialize;
use std::collections::BTreeMap;
use std::env;
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::Path;

#[derive(Debug, Deserialize)]
struct TokeiConfig {
    languages: BTreeMap<String, TokeiLanguage>,
}

#[derive(Debug, Deserialize)]
struct TokeiLanguage {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    line_comment: Vec<String>,
    #[serde(default)]
    multi_line_comments: Vec<Vec<String>>,
    #[serde(default)]
    quotes: Vec<Vec<String>>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    important_syntax: Vec<String>,
}

fn main() {
    let languages_path = Path::new("languages.json");
    if !languages_path.exists() {
        // Fallback or error if languages.json is missing
        panic!("languages.json not found in {}", env::current_dir().unwrap().display());
    }

    let file = File::open(languages_path).expect("failed to open languages.json");
    let reader = BufReader::new(file);
    let config: TokeiConfig = serde_json::from_reader(reader).expect("failed to parse languages.json");

    let out_dir = env::var("OUT_DIR").unwrap();
    let dest_path = Path::new(&out_dir).join("languages_generated.rs");
    let mut f = File::create(&dest_path).unwrap();

    // Generate Header
    writeln!(f, "// Generated language database from Tokei's languages.json").unwrap();
    writeln!(f, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]").unwrap();
    writeln!(f, "pub enum LanguageType {{").unwrap();
    for lang_name in config.languages.keys() {
        writeln!(f, "    {},", escape_ident(lang_name)).unwrap();
    }
    writeln!(f, "}}").unwrap();
    writeln!(f, "").unwrap();

    writeln!(f, "pub struct LanguageRules {{").unwrap();
    writeln!(f, "    pub name: &'static str,").unwrap();
    writeln!(f, "    pub line_comments: &'static [&'static str],").unwrap();
    writeln!(f, "    pub multi_line: &'static [(&'static str, &'static str)],").unwrap();
    writeln!(f, "    pub doc_prefixes: &'static [&'static str],").unwrap();
    writeln!(f, "}}").unwrap();
    writeln!(f, "").unwrap();

    // Generate individual rule constants
    for (lang_key, lang) in &config.languages {
        let name = lang.name.as_ref().unwrap_or(lang_key);
        let ident = escape_ident(lang_key);

        writeln!(f, "pub const RULES_{}: LanguageRules = LanguageRules {{", ident).unwrap();
        writeln!(f, "    name: r#\"{}\"#,", name).unwrap();
        
        write!(f, "    line_comments: &[").unwrap();
        for lc in &lang.line_comment {
             write!(f, "r#\"{}\"#, ", lc).unwrap();
        }
        writeln!(f, "],").unwrap();

        write!(f, "    multi_line: &[").unwrap();
        for ml in &lang.multi_line_comments {
            if ml.len() == 2 {
                write!(f, "(r#\"{}\"#, r#\"{}\"#), ", ml[0], ml[1]).unwrap();
            }
        }
        writeln!(f, "],").unwrap();

        write!(f, "    doc_prefixes: &[").unwrap();
        for ds in &lang.important_syntax {
             write!(f, "r#\"{}\"#, ", ds).unwrap();
        }
        writeln!(f, "],").unwrap();

        writeln!(f, "}};").unwrap();
    }

    // Generate get_language function
    writeln!(f, "pub fn get_language_info(filename: &str, ext: &str) -> Option<(LanguageType, LanguageRules)> {{").unwrap();
    writeln!(f, "    // First check exact filename").unwrap();
    writeln!(f, "    match filename.to_lowercase().as_str() {{").unwrap();

    let mut name_map: BTreeMap<String, String> = BTreeMap::new();
    for (lang_key, lang) in &config.languages {
        let ident = escape_ident(lang_key);
        for name in &lang.filenames {
            name_map.insert(name.to_lowercase(), ident.clone());
        }
    }

    for (name, ident) in name_map {
        writeln!(f, "        r#\"{}\"# => return Some((LanguageType::{}, RULES_{})),", name, ident, ident).unwrap();
    }
    writeln!(f, "        _ => {{}}").unwrap();
    writeln!(f, "    }}").unwrap();

    writeln!(f, "    // Then check extension").unwrap();
    writeln!(f, "    match ext.to_lowercase().as_str() {{").unwrap();
    
    let mut ext_map: BTreeMap<String, String> = BTreeMap::new();
    for (lang_key, lang) in &config.languages {
        let ident = escape_ident(lang_key);
        for ext in &lang.extensions {
            ext_map.insert(ext.to_lowercase(), ident.clone());
        }
    }

    for (ext, ident) in ext_map {
        writeln!(f, "        r#\"{}\"# => Some((LanguageType::{}, RULES_{})),", ext, ident, ident).unwrap();
    }

    writeln!(f, "        _ => None,").unwrap();
    writeln!(f, "    }}").unwrap();
    writeln!(f, "}}").unwrap();

    println!("cargo:rerun-if-changed=languages.json");
    println!("cargo:rerun-if-changed=build.rs");
}

fn escape_ident(name: &str) -> String {
    // Basic escape for Rust identifiers
    name.replace('-', "_")
        .replace('+', "_Plus")
        .replace(' ', "_")
        .replace('#', "_Sharp")
        .replace('.', "_")
        .replace('\'', "_")
        .replace('(', "_")
        .replace(')', "_")
        .replace('/', "_")
}
