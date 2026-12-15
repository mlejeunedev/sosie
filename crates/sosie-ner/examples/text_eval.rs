//! Compares text detection pipelines on the annotated corpus: sosie's rules
//! alone, the NER model alone, and both merged (`sosie::text::detect`).
//!
//! ```text
//! # Rules only (no model needed)
//! cargo run -p sosie-ner --release --features sosie --example text_eval -- --data fixtures/eval/text
//! # Rules vs NER vs rules + NER
//! cargo run -p sosie-ner --release --features sosie --example text_eval -- --data fixtures/eval/text --model models/xlmr-ner-hrl
//! ```
//!
//! Recall: share of gold entities touched by a span (of the right kind, then of
//! any kind). Precision: share of spans touching a gold entity of any kind (an
//! address tagged as a place is still personal data, and still redacted).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use sosie::text::{self, EntityModel, PiiKind, Span};
use sosie_ner::Ner;

#[derive(Parser)]
struct Args {
    /// Directory of annotated `*.jsonl` documents.
    #[arg(long)]
    data: PathBuf,
    /// NER model directory; without it, only the rules are evaluated.
    #[arg(long)]
    model: Option<PathBuf>,
    /// Print the gold entities of this label (`PER`, `ADDRESS`…) that the last
    /// pipeline does not find with the right kind.
    #[arg(long)]
    misses: Option<String>,
}

#[derive(Deserialize)]
struct Gold {
    start: usize,
    end: usize,
    label: String,
}

#[derive(Deserialize)]
struct Doc {
    text: String,
    entities: Vec<Gold>,
}

/// Gold labels and the span kinds that count as "the right kind".
fn expected(label: &str) -> &'static [PiiKind] {
    match label {
        "PER" => &[PiiKind::Person],
        "LOC" => &[PiiKind::Location, PiiKind::Postcode],
        "ORG" => &[PiiKind::Organization],
        "ADDRESS" => &[PiiKind::Address],
        "PHONE" => &[PiiKind::Phone],
        "EMAIL" => &[PiiKind::Email],
        "IBAN" => &[PiiKind::Iban],
        _ => &[],
    }
}

#[derive(Default)]
struct Score {
    /// label -> (gold, found with the right kind, found with any kind)
    recall: BTreeMap<String, (usize, usize, usize)>,
    predicted: usize,
    predicted_hit: usize,
    time: Duration,
}

fn overlaps(s: &Span, g: &Gold) -> bool {
    s.start < g.end && g.start < s.end
}

fn evaluate(docs: &[Doc], detect: impl Fn(&str) -> Result<Vec<Span>>) -> Result<Score> {
    let mut score = Score::default();
    let start = Instant::now();
    for doc in docs {
        let spans = detect(&doc.text)?;
        for g in &doc.entities {
            let e = score.recall.entry(g.label.clone()).or_default();
            e.0 += 1;
            let touching: Vec<&Span> = spans.iter().filter(|s| overlaps(s, g)).collect();
            e.1 += usize::from(
                touching
                    .iter()
                    .any(|s| expected(&g.label).contains(&s.kind)),
            );
            e.2 += usize::from(!touching.is_empty());
        }
        score.predicted += spans.len();
        score.predicted_hit += spans
            .iter()
            .filter(|s| doc.entities.iter().any(|g| overlaps(s, g)))
            .count();
    }
    score.time = start.elapsed();
    Ok(score)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut docs = Vec::new();
    for entry in
        std::fs::read_dir(&args.data).with_context(|| format!("reading {}", args.data.display()))?
    {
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

    let mut pipelines: Vec<(&str, Score)> =
        vec![("rules", evaluate(&docs, |t| text::detect(t, None))?)];
    if let Some(dir) = &args.model {
        let ner = Ner::load(dir)?;
        pipelines.push(("NER", evaluate(&docs, |t| ner.find(t))?));
        pipelines.push((
            "rules + NER",
            evaluate(&docs, |t| text::detect(t, Some(&ner as &dyn EntityModel)))?,
        ));
    }

    if let Some(label) = &args.misses {
        let ner = args.model.as_ref().map(|dir| Ner::load(dir)).transpose()?;
        let model = ner.as_ref().map(|n| n as &dyn EntityModel);
        println!(
            "{label} not found with the right kind by {}:",
            pipelines.last().unwrap().0
        );
        for doc in &docs {
            print_misses(doc, &text::detect(&doc.text, model)?, label);
        }
        println!();
    }

    let pct = |a: usize, b: usize| {
        if b == 0 {
            "-".to_string()
        } else {
            format!("{:.0} %", 100.0 * a as f64 / b as f64)
        }
    };
    let names: Vec<&str> = pipelines.iter().map(|(n, _)| *n).collect();
    println!("Recall: right kind (any kind), {} documents\n", docs.len());
    println!("| type | n | {} |", names.join(" | "));
    println!("|---|---|{}", "---|".repeat(names.len()));
    let labels: Vec<String> = pipelines[0].1.recall.keys().cloned().collect();
    let (mut total, mut hits) = (0, vec![0; pipelines.len()]);
    for label in &labels {
        let n = pipelines[0].1.recall[label].0;
        total += n;
        let cells: Vec<String> = pipelines
            .iter()
            .enumerate()
            .map(|(i, (_, s))| {
                let (_, right, any) = s.recall[label];
                hits[i] += any;
                format!("{} ({})", pct(right, n), pct(any, n))
            })
            .collect();
        println!("| {label} | {n} | {} |", cells.join(" | "));
    }
    let any: Vec<String> = hits.iter().map(|&h| pct(h, total)).collect();
    println!("| **all, any kind** | {total} | {} |", any.join(" | "));
    let precision: Vec<String> = pipelines
        .iter()
        .map(|(_, s)| pct(s.predicted_hit, s.predicted))
        .collect();
    println!("| **precision** | | {} |", precision.join(" | "));
    let chars: usize = docs.iter().map(|d| d.text.chars().count()).sum();
    let speed: Vec<String> = pipelines
        .iter()
        .map(|(_, s)| {
            format!(
                "{:.0} ms",
                s.time.as_secs_f64() * 1000.0 / (chars as f64 / 2500.0)
            )
        })
        .collect();
    println!("| **time per page** | | {} |", speed.join(" | "));
    Ok(())
}

fn print_misses(doc: &Doc, spans: &[Span], label: &str) {
    for g in doc.entities.iter().filter(|g| g.label == label) {
        let touching: Vec<String> = spans
            .iter()
            .filter(|s| overlaps(s, g))
            .map(|s| format!("{:?} `{}`", s.kind, &doc.text[s.start..s.end]))
            .collect();
        if !spans
            .iter()
            .any(|s| overlaps(s, g) && expected(label).contains(&s.kind))
        {
            println!(
                "  `{}` -> {}",
                &doc.text[g.start..g.end],
                touching.join(", ")
            );
        }
    }
}
