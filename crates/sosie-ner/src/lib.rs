//! Offline named-entity recognition: finds people, places and organizations in
//! free text, with a token-classification transformer run by
//! [candle](https://github.com/huggingface/candle) on CPU.
//!
//! Independent of sosie by default. With the `sosie` feature, [`Ner`]
//! implements `sosie::text::EntityModel` (module `bridge`): sosie's rules and
//! the model are then merged by `sosie::text::detect`. Nothing here touches the network: the model is a
//! local directory holding `config.json`, `model.safetensors` and
//! `tokenizer.json` (Hugging Face layout).
//!
//! Supported architectures: DistilBERT and XLM-RoBERTa token classifiers with
//! BIO labels (`B-PER`, `I-LOC`…). Plan: `docs/ROADMAP_IA.md`, phase 2.

use std::path::Path;

use anyhow::{Context, Result, bail};
use candle_core::{D, DType, Device, Tensor};
use candle_nn::{Linear, Module, VarBuilder, linear};
use candle_transformers::models::{distilbert, xlm_roberta};
use serde::Deserialize;
use tokenizers::Tokenizer;

#[cfg(feature = "sosie")]
pub mod bridge;

/// An entity found in the input text. Offsets are **byte** offsets into the
/// `&str` given to [`Ner::predict`], always on `char` boundaries.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub start: usize,
    pub end: usize,
    /// Entity type without the BIO prefix: `PER`, `LOC`, `ORG`, `DATE`…
    pub label: String,
    /// Mean probability of the entity's tokens.
    pub score: f32,
}

enum Encoder {
    DistilBert(distilbert::DistilBertModel),
    XlmRoberta(xlm_roberta::XLMRobertaModel),
}

/// A loaded NER model.
pub struct Ner {
    encoder: Encoder,
    classifier: Linear,
    tokenizer: Tokenizer,
    labels: Vec<String>,
    device: Device,
}

#[derive(Deserialize)]
struct Common {
    model_type: String,
    id2label: std::collections::BTreeMap<String, String>,
}

/// Texts are cut into chunks of at most this many bytes, at a sentence or word
/// boundary, so that a chunk stays well under the 512-token limit.
const CHUNK_BYTES: usize = 1200;

/// The model's hard limit, special tokens included.
const MAX_TOKENS: usize = 512;

impl Ner {
    /// Loads a model directory (`config.json`, `model.safetensors`,
    /// `tokenizer.json`). Never downloads anything.
    pub fn load(dir: &Path) -> Result<Self> {
        let device = Device::Cpu;
        let config_text = std::fs::read_to_string(dir.join("config.json"))
            .with_context(|| format!("reading {}/config.json", dir.display()))?;
        let common: Common = serde_json::from_str(&config_text).context("config.json")?;

        let mut labels = vec![String::new(); common.id2label.len()];
        for (id, label) in common.id2label {
            let id: usize = id.parse().context("id2label key")?;
            *labels.get_mut(id).context("id2label is not dense")? = label;
        }

        let weights = dir.join("model.safetensors");
        // SAFETY: memory-maps a local file that must not change while loaded.
        let vb = unsafe { VarBuilder::from_mmaped_safetensors(&[&weights], DType::F32, &device) }
            .with_context(|| format!("loading {}", weights.display()))?;

        let (encoder, hidden) = match common.model_type.as_str() {
            "distilbert" => {
                let config: distilbert::Config = serde_json::from_str(&config_text)?;
                let model = distilbert::DistilBertModel::load(vb.clone(), &config)?;
                (Encoder::DistilBert(model), config.dim)
            }
            "xlm-roberta" | "roberta" | "camembert" => {
                let config: xlm_roberta::Config = serde_json::from_str(&config_text)?;
                let model = xlm_roberta::XLMRobertaModel::new(&config, vb.pp("roberta"))?;
                (Encoder::XlmRoberta(model), config.hidden_size)
            }
            other => bail!("unsupported model_type `{other}` (expected distilbert or xlm-roberta)"),
        };
        let classifier = linear(hidden, labels.len(), vb.pp("classifier"))?;

        let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json"))
            .map_err(|e| anyhow::anyhow!("{e}"))
            .with_context(|| format!("loading {}/tokenizer.json", dir.display()))?;

        Ok(Ner {
            encoder,
            classifier,
            tokenizer,
            labels,
            device,
        })
    }

    /// The entity types this model predicts (`PER`, `LOC`…), BIO prefixes removed.
    pub fn entity_types(&self) -> Vec<String> {
        let mut types: Vec<String> = self
            .labels
            .iter()
            .filter_map(|l| l.split_once('-').map(|(_, t)| t.to_string()))
            .collect();
        types.sort();
        types.dedup();
        types
    }

    /// Finds the entities of `text`, in order.
    pub fn predict(&self, text: &str) -> Result<Vec<Entity>> {
        let mut out = Vec::new();
        for (offset, chunk) in chunks(text, CHUNK_BYTES) {
            for mut e in self.predict_chunk(chunk)? {
                e.start += offset;
                e.end += offset;
                out.push(e);
            }
        }
        Ok(out)
    }

    fn predict_chunk(&self, text: &str) -> Result<Vec<Entity>> {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let n = encoding.get_ids().len().min(MAX_TOKENS);
        let ids = Tensor::new(&encoding.get_ids()[..n], &self.device)?.unsqueeze(0)?;

        let hidden = match &self.encoder {
            // candle's DistilBERT masks where the mask is 1: nothing to mask here.
            Encoder::DistilBert(m) => {
                m.forward(&ids, &Tensor::zeros((1, n), DType::U8, &self.device)?)?
            }
            // XLM-RoBERTa follows the Hugging Face convention: 1 = attend.
            Encoder::XlmRoberta(m) => m.forward(
                &ids,
                &Tensor::ones((1, n), DType::U32, &self.device)?,
                &Tensor::zeros((1, n), DType::U32, &self.device)?,
                None,
                None,
                None,
            )?,
        };
        let probs = candle_nn::ops::softmax(&self.classifier.forward(&hidden)?, D::Minus1)?
            .squeeze(0)?
            .to_vec2::<f32>()?;

        let tokens: Vec<Token> = encoding.get_offsets()[..n]
            .iter()
            .zip(encoding.get_special_tokens_mask())
            .zip(probs)
            .filter(|((_, special), _)| **special == 0)
            .filter(|(((start, end), _), _)| end > start)
            .map(|(((start, end), _), p)| {
                let (best, prob) = p
                    .iter()
                    .copied()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or((0, 0.0));
                Token {
                    start: *start,
                    end: *end,
                    label: &self.labels[best],
                    prob,
                }
            })
            .collect();
        Ok(aggregate(text, &tokens))
    }
}

struct Token<'a> {
    start: usize,
    end: usize,
    label: &'a str,
    prob: f32,
}

/// Merges BIO-tagged tokens into entities. A sub-word token (glued to the
/// previous one) always joins the current entity, whatever its own tag: models
/// often tag `Lef` `B-PER` and `ebvre` `O`.
fn aggregate(text: &str, tokens: &[Token]) -> Vec<Entity> {
    // Offsets come from the tokenizer: widen any that falls inside a character,
    // slicing there would panic.
    let tokens: Vec<Token> = tokens
        .iter()
        .map(|t| Token {
            start: text.floor_char_boundary(t.start),
            end: text.ceil_char_boundary(t.end),
            ..*t
        })
        .collect();
    let mut out: Vec<Entity> = Vec::new();
    let mut current: Option<(Entity, usize)> = None; // (entity, token count)

    let close = |current: &mut Option<(Entity, usize)>, out: &mut Vec<Entity>| {
        if let Some((mut e, count)) = current.take() {
            e.score /= count as f32;
            out.push(e);
        }
    };

    for (i, t) in tokens.iter().enumerate() {
        // Punctuation never extends an entity: "Lefebvre," must stop at the comma.
        let glued = i > 0
            && tokens[i - 1].end == t.start
            && text[t.start..t.end].starts_with(|c: char| c.is_alphanumeric());
        let (prefix, kind) = t.label.split_once('-').unwrap_or(("O", ""));

        if glued && let Some((e, count)) = current.as_mut() {
            e.end = t.end;
            e.score += t.prob;
            *count += 1;
            continue;
        }
        // A line break ends an entity: a signature block puts a name and its
        // company on consecutive lines, and the model may tag both `I-`.
        let continues = prefix == "I"
            && current.as_ref().is_some_and(|(e, _)| {
                // Token offsets may overlap (`▁` pieces): no gap, no break.
                e.label == kind
                    && !text
                        .get(e.end.min(t.start)..t.start)
                        .is_some_and(|gap| gap.contains('\n'))
            });
        if continues {
            let (e, count) = current.as_mut().expect("checked");
            e.end = t.end;
            e.score += t.prob;
            *count += 1;
        } else {
            close(&mut current, &mut out);
            if prefix != "O" {
                current = Some((
                    Entity {
                        start: t.start,
                        end: t.end,
                        label: kind.to_string(),
                        score: t.prob,
                    },
                    1,
                ));
            }
        }
    }
    close(&mut current, &mut out);

    for e in &mut out {
        widen_to_words(text, e);
        trim_punctuation(text, e);
    }
    out.retain(|e| e.end > e.start);
    out
}

/// Drops leading/trailing spaces and punctuation that the model tagged along
/// (`Lefebvre,` -> `Lefebvre`); inner ones stay (`Jean-Pierre`, `M. Dupont`).
fn trim_punctuation(text: &str, e: &mut Entity) {
    let junk = |c: char| c.is_whitespace() || ",.;:!?()[]{}\"'«»“”".contains(c);
    let span = &text[e.start..e.end];
    let trimmed_start = span.len() - span.trim_start_matches(junk).len();
    let trimmed_end = span.trim_end_matches(junk).len();
    if trimmed_end <= trimmed_start {
        e.end = e.start;
        return;
    }
    e.end = e.start + trimmed_end;
    e.start += trimmed_start;
}

/// Extends an entity that starts or ends inside a word to the whole word.
fn widen_to_words(text: &str, e: &mut Entity) {
    let is_word = |c: char| c.is_alphanumeric() || c == '-' || c == '\'';
    while let Some(c) = text[..e.start].chars().next_back() {
        if !is_word(c) {
            break;
        }
        e.start -= c.len_utf8();
    }
    while let Some(c) = text[e.end..].chars().next() {
        if !is_word(c) {
            break;
        }
        e.end += c.len_utf8();
    }
}

/// Cuts `text` into `(byte offset, chunk)` pieces of at most `max` bytes,
/// preferably after a line break, then a sentence end, then a space.
fn chunks(text: &str, max: usize) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    while text.len() - start > max {
        let mut limit = start + max;
        while !text.is_char_boundary(limit) {
            limit -= 1;
        }
        let window = &text[start..limit];
        let cut = ["\n", ". ", "! ", "? ", " "]
            .iter()
            .find_map(|sep| window.rfind(sep).map(|i| i + sep.len()))
            .filter(|&i| i > 0)
            .unwrap_or(window.len());
        out.push((start, &text[start..start + cut]));
        start += cut;
    }
    if start < text.len() {
        out.push((start, &text[start..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok<'a>(text: &str, word: &str, from: usize, label: &'a str) -> Token<'a> {
        let start = text[from..].find(word).unwrap() + from;
        Token {
            start,
            end: start + word.len(),
            label,
            prob: 0.9,
        }
    }

    #[test]
    fn bio_tags_become_entities() {
        let text = "Claire Martin habite à Tours.";
        let tokens = [
            tok(text, "Claire", 0, "B-PER"),
            tok(text, "Martin", 0, "I-PER"),
            tok(text, "habite", 0, "O"),
            tok(text, "Tours", 0, "B-LOC"),
        ];
        let entities = aggregate(text, &tokens);
        let found: Vec<(&str, &str)> = entities
            .iter()
            .map(|e| (&text[e.start..e.end], e.label.as_str()))
            .collect();
        assert_eq!(found, [("Claire Martin", "PER"), ("Tours", "LOC")]);
    }

    #[test]
    fn subwords_join_the_entity_and_words_are_completed() {
        let text = "M. Lefebvre arrive.";
        // "Lef" tagged B-PER, "eb" glued and tagged O: still one entity.
        let tokens = [
            Token {
                start: 3,
                end: 6,
                label: "B-PER",
                prob: 0.8,
            },
            Token {
                start: 6,
                end: 8,
                label: "O",
                prob: 0.6,
            },
        ];
        let entities = aggregate(text, &tokens);
        assert_eq!(entities.len(), 1);
        assert_eq!(
            &text[entities[0].start..entities[0].end],
            "Lefebvre",
            "widened to the word"
        );
    }

    #[test]
    fn a_line_break_ends_an_entity() {
        let text = "Gaspard Bonnet\nAcme Corporation";
        let tokens = [
            tok(text, "Gaspard", 0, "B-PER"),
            tok(text, "Bonnet", 0, "I-PER"),
            tok(text, "Acme", 0, "I-PER"),
            tok(text, "Corporation", 0, "I-PER"),
        ];
        let found: Vec<&str> = aggregate(text, &tokens)
            .iter()
            .map(|e| &text[e.start..e.end])
            .collect();
        assert_eq!(found, ["Gaspard Bonnet", "Acme Corporation"]);
    }

    #[test]
    fn glued_punctuation_stays_out() {
        let text = "Lefebvre, bonjour";
        let tokens = [
            Token {
                start: 0,
                end: 8,
                label: "B-PER",
                prob: 0.9,
            },
            Token {
                start: 8,
                end: 9,
                label: "I-PER",
                prob: 0.5,
            },
        ];
        let entities = aggregate(text, &tokens);
        assert_eq!(&text[entities[0].start..entities[0].end], "Lefebvre");
    }

    #[test]
    fn chunks_cover_the_text_at_boundaries() {
        let text = "Une phrase. Une autre phrase ici. Et une troisième, accentuée é.";
        let parts = chunks(text, 20);
        let rebuilt: String = parts.iter().map(|(_, c)| *c).collect();
        assert_eq!(rebuilt, text);
        for (offset, chunk) in &parts {
            assert_eq!(&text[*offset..*offset + chunk.len()], *chunk);
            assert!(chunk.len() <= 20);
        }
    }

    #[test]
    fn offsets_inside_a_character_are_widened() {
        let text = "Zoé Élan";
        // Token ends inside `é` (bytes 2..4), next one starts inside `É` (5..7).
        let tokens = [
            Token {
                start: 0,
                end: 3,
                label: "B-PER",
                prob: 0.9,
            },
            Token {
                start: 3,
                end: 4,
                label: "O",
                prob: 0.9,
            },
            Token {
                start: 6,
                end: 99,
                label: "B-LOC",
                prob: 0.9,
            },
        ];
        let entities = aggregate(text, &tokens);
        let found: Vec<&str> = entities.iter().map(|e| &text[e.start..e.end]).collect();
        assert_eq!(found, ["Zoé", "Élan"]);
    }
}
