//! Try or evaluate a NER model directory, fully offline.
//!
//! ```text
//! # Entities of one text
//! cargo run -p sosie-ner --release --example ner_eval -- --model models/xlmr-ner-hrl --text "Claire Martin habite à Tours."
//! # Precision / recall per type and speed on the annotated corpus
//! cargo run -p sosie-ner --release --example ner_eval -- --model models/xlmr-ner-hrl --data fixtures/eval/text
//! ```
//!
//! Corpus format: `*.jsonl`, one document per line:
//! `{"lang": "fr", "text": "...", "entities": [{"start": 0, "end": 13, "label": "PER"}]}`
//! (byte offsets). Only `PER`, `LOC` and `ORG` are scored: emails, phones and
//! IBANs belong to sosie's rules, not to the model.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use sosie_ner::{Entity, Ner};

const SCORED: &[&str] = &["PER", "LOC", "ORG"];

#[derive(Parser)]
struct Args {
    /// Model directory (config.json, model.safetensors, tokenizer.json).
    #[arg(long)]
    model: PathBuf,
    /// A text to analyze.
    #[arg(long)]
    text: Option<String>,
    /// Directory of annotated `*.jsonl` documents to evaluate on.
    #[arg(long)]
    data: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Gold {
    start: usize,
    end: usize,
    label: String,
}

#[derive(Deserialize)]
struct Doc {
    lang: String,
    text: String,
    entities: Vec<Gold>,
}

#[derive(Default)]
struct Counts {
    gold: usize,
    predicted: usize,
    exact: usize,
    overlap: usize,
    /// Predictions touching a gold entity of this type.
    pred_hit: usize,
    /// Predictions touching any gold entity (an address tagged `LOC` is still PII).
    pred_hit_any: usize,
}

fn overlaps(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn main() -> Result<()> {
    let args = Args::parse();
    let t = Instant::now();
    let ner = Ner::load(&args.model)?;
    println!(
        "model {} loaded in {:.1?} · types {:?}",
        args.model.display(),
        t.elapsed(),
        ner.entity_types()
    );

    if let Some(text) = &args.text {
        for Entity {
            start,
            end,
            label,
            score,
        } in ner.predict(text)?
        {
            println!("  {label:<4} {score:.2}  {}", &text[start..end]);
        }
    }

    let Some(dir) = &args.data else { return Ok(()) };
    let mut docs = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "jsonl") {
            for line in std::fs::read_to_string(&path)?
                .lines()
                .filter(|l| !l.trim().is_empty())
            {
                docs.push(
                    serde_json::from_str::<Doc>(line)
                        .with_context(|| path.display().to_string())?,
                );
            }
        }
    }

    // (lang, type) -> counts
    let mut counts: BTreeMap<(String, String), Counts> = BTreeMap::new();
    let (mut chars, start) = (0usize, Instant::now());
    for doc in &docs {
        chars += doc.text.chars().count();
        let predicted: Vec<Entity> = ner
            .predict(&doc.text)?
            .into_iter()
            .filter(|e| SCORED.contains(&e.label.as_str()))
            .collect();
        for kind in SCORED {
            let c = counts
                .entry((doc.lang.clone(), kind.to_string()))
                .or_default();
            let gold: Vec<&Gold> = doc.entities.iter().filter(|g| g.label == *kind).collect();
            let pred: Vec<&Entity> = predicted.iter().filter(|e| e.label == *kind).collect();
            c.gold += gold.len();
            c.predicted += pred.len();
            for p in &pred {
                let span = (p.start, p.end);
                c.pred_hit += usize::from(gold.iter().any(|g| overlaps(span, (g.start, g.end))));
                c.pred_hit_any += usize::from(
                    doc.entities
                        .iter()
                        .any(|g| overlaps(span, (g.start, g.end))),
                );
            }
            for g in &gold {
                c.exact += usize::from(pred.iter().any(|p| p.start == g.start && p.end == g.end));
                c.overlap += usize::from(
                    pred.iter()
                        .any(|p| overlaps((p.start, p.end), (g.start, g.end))),
                );
            }
        }
    }
    let elapsed = start.elapsed();

    let pct = |a: usize, b: usize| {
        if b == 0 {
            "   -".to_string()
        } else {
            format!("{:>3.0}%", 100.0 * a as f64 / b as f64)
        }
    };
    println!(
        "\n| lang | type | n | recall (overlap) | recall (exact span) | precision (same type) | precision (any PII) |"
    );
    println!("|---|---|---|---|---|---|---|");
    for ((lang, kind), c) in &counts {
        println!(
            "| {lang} | {kind} | {} | {} | {} | {} | {} |",
            c.gold,
            pct(c.overlap, c.gold),
            pct(c.exact, c.gold),
            pct(c.pred_hit, c.predicted),
            pct(c.pred_hit_any, c.predicted)
        );
    }
    println!(
        "\n{} documents, {chars} characters in {:.1?}: {:.0} ms per 1,000 characters (≈ one page = 2,500 characters: {:.0} ms).",
        docs.len(),
        elapsed,
        elapsed.as_secs_f64() * 1000.0 / (chars as f64 / 1000.0),
        elapsed.as_secs_f64() * 1000.0 / (chars as f64 / 2500.0)
    );
    Ok(())
}
