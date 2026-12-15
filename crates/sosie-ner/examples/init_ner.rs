//! `sosie init` with a NER model for prose columns (`notes`, `comment`…).
//!
//! ```text
//! cargo run -p sosie-ner --release --features sosie --example init_ner -- \
//!     --from fixtures/exemples/dumps/01_basic.sql --model models/xlmr-ner-hrl --out sosie.yaml
//! ```
//!
//! Same output as `sosie init`, except that prose columns are also searched for
//! people, places and organizations by the model (reason `text model (…)`).
//! Not part of the `sosie` CLI yet: sosie is published on crates.io and cannot
//! depend on this unpublished crate (see docs/ROADMAP_IA.md, phase 3).

use std::fs::File;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use sosie::scan::{self, Models};
use sosie_ner::Ner;

#[derive(Parser)]
struct Args {
    /// `mysqldump` dump to analyze.
    #[arg(long)]
    from: PathBuf,
    /// NER model directory (config.json, model.safetensors, tokenizer.json).
    #[arg(long)]
    model: PathBuf,
    /// Config file to write.
    #[arg(long, default_value = "sosie.yaml")]
    out: PathBuf,
    /// Without the embedded column model (as `sosie init --no-model`).
    #[arg(long)]
    no_column_model: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let ner = Ner::load(&args.model)?;
    let file =
        File::open(&args.from).with_context(|| format!("opening {}", args.from.display()))?;
    let tables = scan::scan_dump(file)?;
    let t = Instant::now();
    let models = Models::columns(!args.no_column_model).with_text(&ner);
    let init = scan::render_init_yaml(&tables, &models);
    std::fs::write(&args.out, &init.yaml)
        .with_context(|| format!("writing {}", args.out.display()))?;
    println!(
        "{} generated in {:.1?}: {} rule(s), {} decision(s) to make in `review:`.",
        args.out.display(),
        t.elapsed(),
        init.rules,
        init.to_review
    );
    Ok(())
}
