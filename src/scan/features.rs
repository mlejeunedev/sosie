//! Column -> feature vector, shared by sosie (inference) and `tools/sosie-train`
//! (training). Both sides must call [`extract`]: a feature computed differently
//! at training and at inference time silently breaks the model.
//!
//! Plan: `docs/ML_DETECTION.md` (step 3).

use crate::dump::SqlType;

use super::{dict, is_email, is_iban, is_ip, is_phone, normalize};

/// Buckets of hashed character 3–4-grams of the normalized column name.
pub const NAME_BUCKETS: usize = 2048;

/// Statistics computed on the content sample, in vector order.
pub const CONTENT_FEATURE_NAMES: &[&str] = &[
    "len_mean",
    "len_std",
    "digit_share",
    "letter_share",
    "upper_share",
    "space_share",
    "punct_share",
    "words_mean",
    "distinct_ratio",
    "first_name_hits",
    "last_name_hits",
    "city_hits",
    "email_ratio",
    "phone_ratio",
    "ip_ratio",
    "iban_ratio",
];

pub const CONTENT_FEATURES: usize = CONTENT_FEATURE_NAMES.len();

/// One-hot of [`SqlType`] (12 variants + `Other`).
pub const SQL_TYPES: usize = 13;

/// Layout: `[name n-grams | content statistics | SQL type one-hot]`.
pub const FEATURE_DIM: usize = NAME_BUCKETS + CONTENT_FEATURES + SQL_TYPES;

/// A column's feature vector, always `FEATURE_DIM` long.
#[derive(Debug, Clone, PartialEq)]
pub struct Features(pub Vec<f32>);

/// Turns a column (name, declared type, non-null content sample) into a
/// feature vector.
pub fn extract(name: &str, sql_type: &SqlType, samples: &[Vec<u8>]) -> Features {
    let mut v = vec![0.0; FEATURE_DIM];
    name_ngrams(name, &mut v[..NAME_BUCKETS]);
    content_stats(
        samples,
        &mut v[NAME_BUCKETS..NAME_BUCKETS + CONTENT_FEATURES],
    );
    v[NAME_BUCKETS + CONTENT_FEATURES + sql_type_index(sql_type)] = 1.0;
    Features(v)
}

/// FNV-1a, 64 bits: stable across platforms and Rust versions (unlike
/// `DefaultHasher`), so a model trained once keeps working.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Character 3–4-grams of the normalized name (`^first_name$`) plus its whole
/// words, hashed into buckets, L2-normalized.
fn name_ngrams(name: &str, out: &mut [f32]) {
    let normalized = normalize(name).replace(['-', ' ', '.'], "_");
    let words: Vec<&str> = normalized.split('_').filter(|w| !w.is_empty()).collect();
    let marked: Vec<char> = format!("^{}$", words.join("_")).chars().collect();

    let mut hit = |key: &str| {
        let i = (fnv1a(key.as_bytes()) % NAME_BUCKETS as u64) as usize;
        out[i] += 1.0;
    };
    for n in [3, 4] {
        for w in marked.windows(n) {
            hit(&w.iter().collect::<String>());
        }
    }
    for w in &words {
        hit(&format!("w:{w}"));
    }

    let norm = out.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        out.iter_mut().for_each(|x| *x /= norm);
    }
}

/// `ln(1 + x) / ln(1 + scale)`, capped at 1: lengths and word counts on a
/// comparable range.
fn log_scaled(x: f64, scale: f64) -> f32 {
    ((1.0 + x).ln() / (1.0 + scale).ln()).min(1.0) as f32
}

/// Statistics of the content sample, in [`CONTENT_FEATURE_NAMES`] order. All
/// zeros when there is no sample (numeric columns, empty tables).
fn content_stats(samples: &[Vec<u8>], out: &mut [f32]) {
    let texts: Vec<String> = samples
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .filter(|t| !t.is_empty())
        .collect();
    if texts.is_empty() {
        return;
    }
    let n = texts.len() as f64;
    let ratio =
        |pred: &dyn Fn(&str) -> bool| (texts.iter().filter(|t| pred(t)).count() as f64 / n) as f32;

    let lens: Vec<f64> = texts.iter().map(|t| t.chars().count() as f64).collect();
    let len_mean = lens.iter().sum::<f64>() / n;
    let len_std = (lens.iter().map(|l| (l - len_mean).powi(2)).sum::<f64>() / n).sqrt();

    let (mut total, mut digits, mut letters, mut upper, mut spaces, mut punct) =
        (0usize, 0, 0, 0, 0, 0);
    for c in texts.iter().flat_map(|t| t.chars()) {
        total += 1;
        if c.is_ascii_digit() {
            digits += 1;
        } else if c.is_alphabetic() {
            letters += 1;
            if c.is_uppercase() {
                upper += 1;
            }
        } else if c.is_whitespace() {
            spaces += 1;
        } else {
            punct += 1;
        }
    }
    let share = |k: usize, of: usize| if of == 0 { 0.0 } else { k as f32 / of as f32 };

    let words_mean = texts
        .iter()
        .map(|t| t.split_whitespace().count())
        .sum::<usize>() as f64
        / n;
    let mut distinct = texts.clone();
    distinct.sort();
    distinct.dedup();

    let any_word = |t: &str, pred: fn(&str) -> bool| t.split_whitespace().any(pred);

    let stats = [
        log_scaled(len_mean, 1000.0),
        log_scaled(len_std, 1000.0),
        share(digits, total),
        share(letters, total),
        share(upper, letters),
        share(spaces, total),
        share(punct, total),
        log_scaled(words_mean, 200.0),
        (distinct.len() as f64 / n) as f32,
        ratio(&|t| any_word(t, dict::model::is_first_name)),
        ratio(&|t| any_word(t, dict::model::is_last_name)),
        ratio(&|t| dict::model::is_city(t)),
        ratio(&|t| is_email(t)),
        ratio(&|t| is_phone(t)),
        ratio(&|t| is_ip(t)),
        ratio(&|t| is_iban(t)),
    ];
    out.copy_from_slice(&stats);
}

fn sql_type_index(sql_type: &SqlType) -> usize {
    match sql_type {
        SqlType::Int => 0,
        SqlType::Decimal => 1,
        SqlType::Float => 2,
        SqlType::Char => 3,
        SqlType::Text => 4,
        SqlType::Blob => 5,
        SqlType::Date => 6,
        SqlType::DateTime => 7,
        SqlType::Json => 8,
        SqlType::Enum => 9,
        SqlType::Set => 10,
        SqlType::Bit => 11,
        SqlType::Other(_) => 12,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_has_the_declared_dimension() {
        let f = extract("email", &SqlType::Char, &[b"a@b.fr".to_vec()]);
        assert_eq!(f.0.len(), FEATURE_DIM);
        assert_eq!(
            f.0[NAME_BUCKETS + CONTENT_FEATURES + 3],
            1.0,
            "SQL type one-hot"
        );
    }

    #[test]
    fn name_ngrams_are_normalized_and_case_insensitive() {
        let a = extract("firstName", &SqlType::Char, &[]);
        let b = extract("first_name", &SqlType::Char, &[]);
        assert_eq!(a, b);
        let norm: f32 = a.0[..NAME_BUCKETS].iter().map(|x| x * x).sum();
        assert!((norm - 1.0).abs() < 1e-5);
    }

    #[test]
    fn content_stats_follow_the_declared_order() {
        let samples: Vec<Vec<u8>> = ["claire@example.org", "theo@example.org"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let f = extract("x", &SqlType::Char, &samples);
        let stat = |name: &str| {
            let i = CONTENT_FEATURE_NAMES
                .iter()
                .position(|n| *n == name)
                .unwrap();
            f.0[NAME_BUCKETS + i]
        };
        assert_eq!(stat("email_ratio"), 1.0);
        assert_eq!(stat("phone_ratio"), 0.0);
        assert_eq!(stat("distinct_ratio"), 1.0);
        assert_eq!(
            stat("first_name_hits"),
            0.0,
            "whole value is an email, not a word"
        );
    }

    #[test]
    fn hashing_is_stable() {
        // A trained model relies on these bucket positions never changing.
        assert_eq!(fnv1a(b"abc"), 0xe71f_a219_0541_574b);
    }
}
