//! `sosie-train`: builds the labeled corpus and trains the column detection
//! model embedded in sosie.
//!
//! Internal tool, never published.
//! - `corpus`: writes `fixtures/eval/columns.jsonl` from the inventory of
//!   `schemas.rs` and the synthetic generators of `gen.rs`.
//! - `train`: turns every column into a vector with
//!   `sosie::scan::features::extract` (the very function sosie uses at inference
//!   time), trains an MLP with Burn, reports validation metrics and writes the
//!   weights to `src/scan/model.bin` (format: `src/scan/model.rs`).
//!
//! Plan and status: `docs/ML_DETECTION.md` and `docs/ROADMAP_IA.md` (phase 1).

mod schemas;
mod synth;
mod text;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use burn::nn::loss::CrossEntropyLossConfig;
use burn::nn::{Linear, LinearConfig};
use burn::optim::{AdamConfig, GradientsParams};
use burn::prelude::*;
use burn::tensor::activation::relu;
use clap::{Parser, Subcommand};
use rand::{RngExt, SeedableRng};
use serde::{Deserialize, Serialize};
use sosie::dump::mysql::sql_type_from_keyword;
use sosie::scan::features::{FEATURE_DIM, extract};
use sosie::scan::model::{FORMAT_VERSION, LABELS};

/// Schemas held out for validation: the split is by schema, never by column,
/// so that the model is judged on schemas it has never seen.
const VALIDATION_SCHEMAS: &[&str] = &["prestashop", "crm_fr", "hr_en", "marketplace"];

#[derive(Parser)]
#[command(about = "Build the corpus and train sosie's column detection model")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate the labeled corpus (synthetic values only).
    Corpus {
        #[arg(long, default_value = "fixtures/eval/columns.jsonl")]
        out: PathBuf,
        /// Samples per column (sosie samples up to 200).
        #[arg(long, default_value_t = 60)]
        samples: usize,
        /// Records per inventory column, with different samples and name variants.
        #[arg(long, default_value_t = 3)]
        variants: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Generate the annotated free-text corpus for the NER spike (FR + EN).
    TextCorpus {
        #[arg(long, default_value = "fixtures/eval/text")]
        out: PathBuf,
        /// Documents per language.
        #[arg(long, default_value_t = 100)]
        docs: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Train the model and write `model.bin`.
    Train {
        /// Directory holding the labeled `*.jsonl` corpus.
        #[arg(long, default_value = "fixtures/eval")]
        data: PathBuf,
        /// Where to write the trained model.
        #[arg(long, default_value = "src/scan/model.bin")]
        out: PathBuf,
        #[arg(long, default_value_t = 128)]
        hidden: usize,
        #[arg(long, default_value_t = 400)]
        epochs: usize,
        #[arg(long, default_value_t = 1e-3)]
        lr: f64,
        /// After validation, retrain on every schema (validation included) for
        /// the best number of epochs. The reported metrics stay those of the
        /// held-out run.
        #[arg(long)]
        all: bool,
        #[arg(long, default_value_t = 7)]
        seed: u64,
    },
}

#[derive(Serialize, Deserialize)]
struct Record {
    schema: String,
    table: String,
    column: String,
    sql_type: String,
    samples: Vec<String>,
    label: String,
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Corpus {
            out,
            samples,
            variants,
            seed,
        } => corpus(&out, samples, variants, seed),
        Command::TextCorpus { out, docs, seed } => text_corpus(&out, docs, seed),
        Command::Train {
            data,
            out,
            hidden,
            epochs,
            lr,
            all,
            seed,
        } => train(&data, &out, hidden, epochs, lr, all, seed),
    }
}

// ---------------------------------------------------------------------------
// corpus
// ---------------------------------------------------------------------------

/// MySQL never quotes these: `scan_dump` gets no sample for them.
fn is_unquoted(sql_type: &str) -> bool {
    matches!(sql_type, "int" | "bigint" | "decimal" | "float" | "double")
}

/// Name variants with label-neutral prefixes, so the model doesn't learn the
/// exact inventory names by heart.
fn name_variant(column: &str, variant: usize, rng: &mut synth::Rng) -> String {
    const PREFIXES: &[&str] = &["main", "old", "tmp", "ext", "billing", "default", "legacy"];
    match variant {
        0 => column.to_string(),
        _ => {
            let prefix = PREFIXES[rng.random_range(0..PREFIXES.len())];
            if column.chars().any(char::is_uppercase) && !column.contains('_') {
                let mut c = column.chars();
                let first = c
                    .next()
                    .map(|f| f.to_uppercase().collect::<String>())
                    .unwrap_or_default();
                format!("{prefix}{first}{}", c.as_str())
            } else {
                format!("{prefix}_{column}")
            }
        }
    }
}

fn corpus(out: &Path, samples: usize, variants: usize, seed: u64) -> Result<()> {
    let mut rng = synth::Rng::seed_from_u64(seed);
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = fs::File::create(out).with_context(|| format!("creating {}", out.display()))?;
    let mut count = 0;
    let mut per_label: BTreeMap<&str, usize> = BTreeMap::new();

    for line in schemas::INVENTORY
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [schema, table, column, sql_type, generator] = parts[..] else {
            bail!("bad inventory line: `{line}`");
        };
        let label = schemas::label_of(generator);
        for v in 0..variants {
            let n = if is_unquoted(sql_type) {
                0
            } else {
                rng.random_range(samples / 2..=samples)
            };
            let record = Record {
                schema: schema.into(),
                table: table.into(),
                column: name_variant(column, v, &mut rng),
                sql_type: sql_type.into(),
                samples: (0..n)
                    .map(|_| schemas::generate(generator, &mut rng))
                    .collect(),
                label: label.into(),
            };
            serde_json::to_writer(&mut file, &record)?;
            file.write_all(b"\n")?;
            count += 1;
            *per_label.entry(label).or_default() += 1;
        }
    }

    println!("{count} columns written to {}", out.display());
    for (label, n) in per_label {
        println!("  {label:<13} {n}");
    }
    Ok(())
}

fn text_corpus(dir: &Path, docs: usize, seed: u64) -> Result<()> {
    let mut rng = synth::Rng::seed_from_u64(seed);
    fs::create_dir_all(dir)?;
    for lang in ["fr", "en"] {
        let path = dir.join(format!("{lang}.jsonl"));
        let mut file = fs::File::create(&path)?;
        let mut entities = 0;
        for _ in 0..docs {
            let doc = text::document(&mut rng, lang);
            entities += doc.entities.len();
            serde_json::to_writer(&mut file, &doc)?;
            file.write_all(b"\n")?;
        }
        println!(
            "{docs} documents ({entities} entities) written to {}",
            path.display()
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// train
// ---------------------------------------------------------------------------

#[derive(Module, Debug)]
struct Mlp {
    hidden: Linear,
    output: Linear,
}

impl Mlp {
    fn new(hidden: usize, device: &Device) -> Self {
        Mlp {
            hidden: LinearConfig::new(FEATURE_DIM, hidden).init(device),
            output: LinearConfig::new(hidden, LABELS.len()).init(device),
        }
    }

    fn forward(&self, x: Tensor<2>) -> Tensor<2> {
        self.output.forward(relu(self.hidden.forward(x)))
    }
}

struct Split {
    x: Vec<f32>,
    y: Vec<i64>,
}

impl Split {
    fn len(&self) -> usize {
        self.y.len()
    }

    fn tensors(&self, device: &Device) -> (Tensor<2>, Tensor<1, Int>) {
        (
            Tensor::from_data(
                TensorData::new(self.x.clone(), [self.len(), FEATURE_DIM]),
                device,
            ),
            Tensor::from_data(TensorData::new(self.y.clone(), [self.len()]), device),
        )
    }
}

fn load_corpus(dir: &Path) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    paths.sort();
    for path in paths {
        let file = fs::File::open(&path)?;
        for (i, line) in BufReader::new(file).lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let record: Record = serde_json::from_str(&line)
                .with_context(|| format!("{}:{}", path.display(), i + 1))?;
            records.push(record);
        }
    }
    if records.is_empty() {
        bail!(
            "no `*.jsonl` record in {} (run `sosie-train corpus` first)",
            dir.display()
        );
    }
    Ok(records)
}

fn split(records: &[Record], keep: impl Fn(&Record) -> bool) -> Result<Split> {
    let mut x = Vec::new();
    let mut y = Vec::new();
    for r in records.iter().filter(|r| keep(r)) {
        let label = LABELS
            .iter()
            .position(|l| *l == r.label)
            .with_context(|| format!("unknown label `{}` ({}.{})", r.label, r.table, r.column))?;
        let samples: Vec<Vec<u8>> = r.samples.iter().map(|s| s.as_bytes().to_vec()).collect();
        x.extend(extract(&r.column, &sql_type_from_keyword(&r.sql_type), &samples).0);
        y.push(label as i64);
    }
    Ok(Split { x, y })
}

fn predict(model: &Mlp, data: &Split, device: &Device) -> Result<Vec<usize>> {
    let (x, _) = data.tensors(device);
    let argmax = model.forward(x).argmax(1).into_data();
    Ok(argmax
        .try_to_vec::<i64>()
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
        .into_iter()
        .map(|i| i as usize)
        .collect())
}

fn loss_of(model: &Mlp, data: &Split, device: &Device) -> Result<f32> {
    let (x, y) = data.tensors(device);
    let loss = CrossEntropyLossConfig::new()
        .init(device)
        .forward(model.forward(x), y);
    Ok(loss
        .into_data()
        .try_to_vec::<f32>()
        .map_err(|e| anyhow::anyhow!("{e:?}"))?[0])
}

/// Full-batch Adam with early stopping on `valid` (when given). Returns the best
/// model and the epoch it was reached at.
fn fit(
    train: &Split,
    valid: Option<&Split>,
    hidden: usize,
    epochs: usize,
    lr: f64,
    device: &Device,
) -> Result<(Mlp, usize)> {
    const PATIENCE: usize = 40;
    let mut model = Mlp::new(hidden, device);
    let mut optim = AdamConfig::new().init();
    let loss_fn = CrossEntropyLossConfig::new().init(device);
    let (x, y) = train.tensors(device);

    let mut best = (f32::INFINITY, model.clone(), 0);
    for epoch in 1..=epochs {
        let loss = loss_fn.forward(model.forward(x.clone()), y.clone());
        let grads = GradientsParams::from_grads(loss.backward(), &model);
        model = optim.step(lr, model, grads);

        if let Some(valid) = valid {
            let v = loss_of(&model, valid, device)?;
            if v < best.0 {
                best = (v, model.clone(), epoch);
            } else if epoch - best.2 >= PATIENCE {
                break;
            }
        }
    }
    Ok(match valid {
        Some(_) => (best.1, best.2),
        None => (model, epochs),
    })
}

/// Per-label precision / recall, plus the safety metric that matters to sosie:
/// the share of sensitive columns flagged as sensitive at all (any label).
fn report(gold: &[i64], pred: &[usize]) {
    let none = 0usize;
    let mut tp = vec![0usize; LABELS.len()];
    let mut fp = vec![0usize; LABELS.len()];
    let mut fn_ = vec![0usize; LABELS.len()];
    for (&g, &p) in gold.iter().zip(pred) {
        let g = g as usize;
        if g == p {
            tp[g] += 1;
        } else {
            fp[p] += 1;
            fn_[g] += 1;
        }
    }
    let pct = |a: usize, b: usize| {
        if b == 0 {
            "   -".to_string()
        } else {
            format!("{:>3.0}%", 100.0 * a as f64 / b as f64)
        }
    };
    println!(
        "  {:<13} {:>9} {:>6} {:>5}",
        "label", "precision", "recall", "n"
    );
    for (i, label) in LABELS.iter().enumerate() {
        let n = tp[i] + fn_[i];
        if n == 0 && fp[i] == 0 {
            continue;
        }
        println!(
            "  {label:<13} {:>9} {:>6} {n:>5}",
            pct(tp[i], tp[i] + fp[i]),
            pct(tp[i], n)
        );
    }
    let sensitive = gold.iter().filter(|&&g| g as usize != none).count();
    let flagged = gold
        .iter()
        .zip(pred)
        .filter(|&(&g, &p)| g as usize != none && p != none)
        .count();
    let false_alarms = gold
        .iter()
        .zip(pred)
        .filter(|&(&g, &p)| g as usize == none && p != none)
        .count();
    let accuracy = gold
        .iter()
        .zip(pred)
        .filter(|&(&g, &p)| g as usize == p)
        .count();
    println!(
        "  accuracy {} · sensitive columns flagged {} ({flagged}/{sensitive}) · false alarms on `none`: {false_alarms}",
        pct(accuracy, gold.len()),
        pct(flagged, sensitive)
    );
}

#[allow(clippy::too_many_arguments)]
fn train(
    data: &Path,
    out: &Path,
    hidden: usize,
    epochs: usize,
    lr: f64,
    all: bool,
    seed: u64,
) -> Result<()> {
    let records = load_corpus(data)?;
    let is_valid = |r: &Record| VALIDATION_SCHEMAS.contains(&r.schema.as_str());
    let train_set = split(&records, |r| !is_valid(r))?;
    let valid_set = split(&records, is_valid)?;
    println!(
        "{} columns: {} train, {} validation (schemas: {})",
        records.len(),
        train_set.len(),
        valid_set.len(),
        VALIDATION_SCHEMAS.join(", ")
    );

    let device = Device::default().autodiff();
    device.seed(seed);

    let (model, best_epoch) = fit(&train_set, Some(&valid_set), hidden, epochs, lr, &device)?;
    println!("best validation loss at epoch {best_epoch}");
    println!("validation (held-out schemas):");
    report(&valid_set.y, &predict(&model, &valid_set, &device)?);

    let model = if all {
        let everything = split(&records, |_| true)?;
        println!(
            "retraining on all {} columns for {best_epoch} epochs",
            everything.len()
        );
        fit(&everything, None, hidden, best_epoch, lr, &device)?.0
    } else {
        model
    };

    let bytes = export(&model, hidden)?;
    fs::write(out, &bytes).with_context(|| format!("writing {}", out.display()))?;
    println!("{} written ({} KB)", out.display(), bytes.len() / 1024);
    Ok(())
}

// ---------------------------------------------------------------------------
// export (format: src/scan/model.rs)
// ---------------------------------------------------------------------------

fn to_vec(t: Tensor<2>) -> Result<(Vec<f32>, [usize; 2])> {
    let dims = t.dims();
    Ok((
        t.into_data()
            .try_to_vec::<f32>()
            .map_err(|e| anyhow::anyhow!("{e:?}"))?,
        dims,
    ))
}

/// int8 weights with one scale per layer, row-major `out x in`. Burn stores a
/// `Linear` weight as `[in, out]`: transposed here.
fn write_layer(buf: &mut Vec<u8>, layer: &Linear) -> Result<()> {
    let (w, [d_in, d_out]) = to_vec(layer.weight.val())?;
    let max = w.iter().fold(0f32, |m, x| m.max(x.abs()));
    let scale = if max == 0.0 { 1.0 } else { max / 127.0 };
    buf.extend(scale.to_le_bytes());
    for o in 0..d_out {
        for i in 0..d_in {
            let q = (w[i * d_out + o] / scale).round().clamp(-127.0, 127.0) as i8;
            buf.push(q as u8);
        }
    }
    let bias = match &layer.bias {
        Some(b) => b
            .val()
            .into_data()
            .try_to_vec::<f32>()
            .map_err(|e| anyhow::anyhow!("{e:?}"))?,
        None => vec![0.0; d_out],
    };
    for b in bias {
        buf.extend(b.to_le_bytes());
    }
    Ok(())
}

fn export(model: &Mlp, hidden: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    buf.extend(b"SOSM");
    buf.extend(FORMAT_VERSION.to_le_bytes());
    buf.extend((FEATURE_DIM as u32).to_le_bytes());
    buf.extend((hidden as u32).to_le_bytes());
    buf.extend((LABELS.len() as u32).to_le_bytes());
    for label in LABELS {
        buf.extend((label.len() as u16).to_le_bytes());
        buf.extend(label.as_bytes());
    }
    write_layer(&mut buf, &model.hidden)?;
    write_layer(&mut buf, &model.output)?;
    Ok(buf)
}
