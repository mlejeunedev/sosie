//! Signal 3: the column detection model trained by `tools/sosie-train`.
//!
//! Plan: `docs/ML_DETECTION.md` (step 4). Consulted by `scan::classify_column`
//! only when the rules stay below `THRESHOLD_MANDATORY`.
//!
//! Contract: the model can only *raise* a score, never lower it, and its score
//! stays in the review zone (`THRESHOLD_REVIEW..THRESHOLD_MANDATORY`): a human
//! confirms every model suggestion in `sosie init`. Inference is a pure Rust
//! forward pass (two matrix-vector products): no ML dependency, deterministic.
//!
//! # `model.bin` format (little-endian)
//!
//! ```text
//! magic        b"SOSM"
//! version      u16            = FORMAT_VERSION
//! input_dim    u32            must equal features::FEATURE_DIM
//! hidden_dim   u32
//! labels       u32 count, then per label: u16 length + UTF-8 bytes (order = LABELS)
//! per layer    f32 scale, then i8 weights (row-major, out x in), then f32 biases
//! ```

use std::sync::OnceLock;

use crate::dump::SqlType;

use super::{Classification, THRESHOLD_MANDATORY, THRESHOLD_REVIEW, features};

pub const FORMAT_VERSION: u16 = 1;

/// Output classes, in model order. `none` = not sensitive; the others are sosie
/// presets, plus `free_text` (review, no preset) and `secret` (`null` preset).
pub const LABELS: &[&str] = &[
    "none",
    "email",
    "first_name",
    "last_name",
    "full_name",
    "phone",
    "iban",
    "bic",
    "ip",
    "address_line",
    "city",
    "postcode",
    "date_shift",
    "siret",
    "siren",
    "vat",
    "secret",
    "free_text",
];

/// A trained two-layer MLP, dequantized at load time.
#[derive(Debug)]
pub struct Model {
    pub input_dim: usize,
    pub hidden_dim: usize,
    pub labels: Vec<String>,
    pub w1: Vec<f32>,
    pub b1: Vec<f32>,
    pub w2: Vec<f32>,
    pub b2: Vec<f32>,
}

/// Below this probability, a model prediction is ignored.
pub const MIN_PROBABILITY: f32 = 0.5;

/// Weights trained by `tools/sosie-train` (`cargo run -p sosie-train -- train`).
static EMBEDDED: &[u8] = include_bytes!("model.bin");

/// Little-endian reader over `model.bin`.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("truncated model".into());
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// int8 weights (`out x in`) with their scale, then `out` f32 biases.
    fn layer(&mut self, d_in: usize, d_out: usize) -> Result<(Vec<f32>, Vec<f32>), String> {
        let scale = self.f32()?;
        let w = self
            .take(d_in * d_out)?
            .iter()
            .map(|&q| f32::from(q as i8) * scale)
            .collect();
        let b = (0..d_out).map(|_| self.f32()).collect::<Result<_, _>>()?;
        Ok((w, b))
    }
}

impl Model {
    /// Parses a `model.bin` (format in the module docs).
    pub fn parse(bytes: &[u8]) -> Result<Model, String> {
        let mut r = Reader(bytes);
        if r.take(4)? != b"SOSM" {
            return Err("not a sosie model (bad magic)".into());
        }
        let version = r.u16()?;
        if version != FORMAT_VERSION {
            return Err(format!("model format {version}, expected {FORMAT_VERSION}"));
        }
        let input_dim = r.u32()?;
        if input_dim != features::FEATURE_DIM {
            return Err(format!(
                "model expects {input_dim} features, sosie computes {}: retrain it",
                features::FEATURE_DIM
            ));
        }
        let hidden_dim = r.u32()?;
        let labels = (0..r.u32()?)
            .map(|_| {
                let len = r.u16()? as usize;
                String::from_utf8(r.take(len)?.to_vec()).map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        if labels.iter().map(String::as_str).ne(LABELS.iter().copied()) {
            return Err("model labels differ from LABELS: retrain it".into());
        }
        let (w1, b1) = r.layer(input_dim, hidden_dim)?;
        let (w2, b2) = r.layer(hidden_dim, labels.len())?;
        if !r.0.is_empty() {
            return Err("trailing bytes after the model".into());
        }
        Ok(Model {
            input_dim,
            hidden_dim,
            labels,
            w1,
            b1,
            w2,
            b2,
        })
    }

    /// The embedded model, parsed once. `None` if it doesn't match this build
    /// (detection then falls back to rules only).
    pub fn embedded() -> Option<&'static Model> {
        static MODEL: OnceLock<Option<Model>> = OnceLock::new();
        MODEL.get_or_init(|| Model::parse(EMBEDDED).ok()).as_ref()
    }

    /// Class probabilities (softmax), in [`LABELS`] order.
    pub fn predict(&self, x: &[f32]) -> Vec<f32> {
        let hidden: Vec<f32> = (0..self.hidden_dim)
            .map(|o| {
                let row = &self.w1[o * self.input_dim..(o + 1) * self.input_dim];
                let z = self.b1[o] + row.iter().zip(x).map(|(w, x)| w * x).sum::<f32>();
                z.max(0.0)
            })
            .collect();
        let logits: Vec<f32> = (0..self.labels.len())
            .map(|o| {
                let row = &self.w2[o * self.hidden_dim..(o + 1) * self.hidden_dim];
                self.b2[o] + row.iter().zip(&hidden).map(|(w, h)| w * h).sum::<f32>()
            })
            .collect();
        let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let exp: Vec<f32> = logits.iter().map(|l| (l - max).exp()).collect();
        let sum: f32 = exp.iter().sum();
        exp.into_iter().map(|e| e / sum).collect()
    }
}

/// The preset `init` proposes for a model label (`None`: review with `null`).
fn preset_of(label: &str) -> Option<&'static str> {
    match label {
        "secret" => Some("null"),
        "free_text" | "none" => None,
        other => LABELS.iter().copied().find(|l| *l == other),
    }
}

/// Predicts a sensitive type for a column. `None` when no model is embedded,
/// when it predicts `none`, or when it isn't confident enough. The score is
/// mapped into the review zone, never above it.
pub fn classify_by_model(
    name: &str,
    sql_type: &SqlType,
    samples: &[Vec<u8>],
) -> Option<Classification> {
    let model = Model::embedded()?;
    let probs = model.predict(&features::extract(name, sql_type, samples).0);
    let (best, &p) = probs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let label = LABELS[best];
    if label == "none" || p < MIN_PROBABILITY {
        return None;
    }
    let span = THRESHOLD_MANDATORY - THRESHOLD_REVIEW;
    Some(Classification {
        score: THRESHOLD_REVIEW + span * f64::from(p) * 0.99,
        preset: preset_of(label),
        reason: format!("model ({label}, p={p:.2})"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_model_matches_this_build() {
        let model = Model::parse(EMBEDDED).expect("src/scan/model.bin is valid");
        assert_eq!(model.input_dim, features::FEATURE_DIM);
        let probs = model.predict(&vec![0.0; model.input_dim]);
        assert_eq!(probs.len(), LABELS.len());
        assert!((probs.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn model_scores_stay_in_the_review_zone() {
        let samples: Vec<Vec<u8>> = ["Rennes", "Tours", "Lyon", "Brest"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        for name in ["label", "x", "CLI_VIL", "home_town"] {
            if let Some(c) = classify_by_model(name, &SqlType::Char, &samples) {
                assert!(c.is_review() && !c.is_mandatory(), "{name}: {}", c.score);
                assert!(c.reason.starts_with("model ("));
            }
        }
    }

    #[test]
    fn rejects_a_model_of_another_shape() {
        assert!(Model::parse(b"nope").is_err());
        let mut bytes = EMBEDDED.to_vec();
        bytes.push(0);
        assert!(Model::parse(&bytes).is_err(), "trailing bytes");
    }
}
