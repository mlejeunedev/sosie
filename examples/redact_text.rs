//! Redacts the personal data of a text file with sosie's text rules (no model).
//!
//! ```text
//! cargo run --example redact_text -- letter.txt
//! cargo run --example redact_text -- letter.txt --fake my-secret --spans
//! echo "Call Mr Smith at +44 20 7946 0958" | cargo run --example redact_text -- --lang en
//! ```
//!
//! Each paragraph (blank-line separated) is analyzed, names found in one are
//! also replaced in the others, and the same value always gets the same label.

use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;

use sosie::text::{self, Lang, Redactor};

#[derive(Parser, Debug)]
#[command(about = "Replace the personal data of a text with labels or fakes.")]
struct Args {
    /// Text file to redact. Defaults to stdin.
    file: Option<PathBuf>,
    /// Label language: `fr` (`[PERSONNE_1]`) or `en` (`[PERSON_1]`).
    #[arg(long, default_value = "fr")]
    lang: String,
    /// Realistic fakes instead of labels, derived from this key.
    #[arg(long)]
    fake: Option<String>,
    /// Also print the detected spans and the replacement table on stderr.
    #[arg(long)]
    spans: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut input = String::new();
    match &args.file {
        Some(path) => {
            input = std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?
        }
        None => {
            std::io::stdin().read_to_string(&mut input)?;
        }
    }
    let lang = if args.lang.eq_ignore_ascii_case("en") {
        Lang::En
    } else {
        Lang::Fr
    };

    let parts: Vec<&str> = input.split("\n\n").collect();
    let spans = text::detect_document(&parts, None)?;
    let mut redactor = match &args.fake {
        Some(key) => Redactor::fake(key.as_bytes(), lang),
        None => Redactor::labels(lang),
    };
    redactor.prepare(parts.iter().zip(&spans).flat_map(|(part, spans)| {
        spans
            .iter()
            .filter(|s| s.kind == text::PiiKind::Person)
            .map(move |s| s.text(part))
    }));

    let out: Vec<String> = parts
        .iter()
        .zip(&spans)
        .map(|(part, spans)| redactor.redact(part, spans))
        .collect();
    print!("{}", out.join("\n\n"));

    if args.spans {
        eprintln!("\n--- spans");
        for (part, spans) in parts.iter().zip(&spans) {
            for s in spans {
                eprintln!(
                    "{:?} {:.2} {:?}  {}",
                    s.kind,
                    s.score,
                    s.source,
                    s.text(part)
                );
            }
        }
        eprintln!("--- replacements");
        for m in redactor.mappings() {
            eprintln!("{}  <-  {}", m.replacement, m.original);
        }
    }
    Ok(())
}
