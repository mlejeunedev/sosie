//! Detection quality on the labeled corpus (`fixtures/eval/columns.jsonl`):
//! rules only vs rules + embedded model, per label.
//!
//! Not part of the normal test run (the corpus is generated, and the numbers
//! are a report, not a pass/fail): run it with
//!
//! ```text
//! cargo run -p sosie-train --release -- corpus
//! cargo test --release --test detection_eval -- --ignored --nocapture
//! ```
//!
//! The model is only judged on the validation schemas (`VALIDATION_SCHEMAS` in
//! `tools/sosie-train`): on the others it has seen the answers. A model trained
//! with `--all` has seen every schema, so its numbers here are optimistic.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;
use sosie::dump::mysql::sql_type_from_keyword;
use sosie::scan::model::LABELS;
use sosie::scan::{Classification, Models, classify_column};

const CORPUS: &str = "fixtures/eval/columns.jsonl";
const VALIDATION_SCHEMAS: &[&str] = &["prestashop", "crm_fr", "hr_en", "marketplace"];

/// The corpus label a classification amounts to (`none` below the review zone).
fn label_of(c: &Classification) -> &'static str {
    if !c.is_review() {
        return "none";
    }
    match c.preset {
        Some("null") => "secret",
        None => "free_text",
        Some(p) => LABELS.iter().copied().find(|l| *l == p).unwrap_or("none"),
    }
}

#[derive(Default)]
struct Tally {
    /// label -> (correct, gold count, predicted count)
    per_label: BTreeMap<&'static str, (usize, usize, usize)>,
    sensitive: usize,
    flagged: usize,
    false_alarms: usize,
    none: usize,
    mandatory: usize,
    mandatory_on_none: usize,
}

impl Tally {
    fn add(&mut self, gold: &'static str, c: &Classification) {
        let pred = label_of(c);
        let gold_entry = self.per_label.entry(gold).or_default();
        gold_entry.1 += 1;
        if gold == pred {
            gold_entry.0 += 1;
        }
        self.per_label.entry(pred).or_default().2 += 1;
        if gold == "none" {
            self.none += 1;
            self.false_alarms += usize::from(c.is_review());
            self.mandatory_on_none += usize::from(c.is_mandatory());
        } else {
            self.sensitive += 1;
            self.flagged += usize::from(c.is_review());
        }
        self.mandatory += usize::from(c.is_mandatory());
    }
}

fn pct(a: usize, b: usize) -> String {
    if b == 0 {
        "   -".into()
    } else {
        format!("{:>3.0}%", 100.0 * a as f64 / b as f64)
    }
}

fn print(title: &str, rules: &Tally, with_model: &Tally) {
    println!("\n## {title}\n");
    println!(
        "| label | n | recall (rules) | recall (rules + model) | precision (rules) | precision (rules + model) |"
    );
    println!("|---|---|---|---|---|---|");
    for label in LABELS {
        let (r_ok, n, r_pred) = rules.per_label.get(label).copied().unwrap_or_default();
        let (m_ok, _, m_pred) = with_model.per_label.get(label).copied().unwrap_or_default();
        if n == 0 && r_pred == 0 && m_pred == 0 {
            continue;
        }
        println!(
            "| {label} | {n} | {} | {} | {} | {} |",
            pct(r_ok, n),
            pct(m_ok, n),
            pct(r_ok, r_pred),
            pct(m_ok, m_pred)
        );
    }
    println!(
        "\nSensitive columns flagged (any label, score ≥ 0.4): rules {} ({}/{}), rules + model {} ({}/{}).",
        pct(rules.flagged, rules.sensitive),
        rules.flagged,
        rules.sensitive,
        pct(with_model.flagged, with_model.sensitive),
        with_model.flagged,
        with_model.sensitive,
    );
    println!(
        "False alarms on `none` columns (review zone): rules {}/{}, rules + model {}/{}. Mandatory (≥ 0.8) on `none`: rules {}, rules + model {}.",
        rules.false_alarms,
        rules.none,
        with_model.false_alarms,
        with_model.none,
        rules.mandatory_on_none,
        with_model.mandatory_on_none,
    );
    assert_eq!(
        rules.mandatory, with_model.mandatory,
        "the model must never reach the mandatory zone"
    );
}

#[test]
#[ignore = "report on the generated corpus: run with --ignored --nocapture"]
fn detection_report() {
    let text = fs::read_to_string(CORPUS)
        .unwrap_or_else(|e| panic!("{CORPUS}: {e} (run `cargo run -p sosie-train -- corpus`)"));
    let (mut all_rules, mut all_model) = (Tally::default(), Tally::default());
    let (mut val_rules, mut val_model) = (Tally::default(), Tally::default());

    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let r: Value = serde_json::from_str(line).expect("valid JSON line");
        let gold: &'static str = LABELS
            .iter()
            .copied()
            .find(|l| *l == r["label"])
            .expect("known label");
        let name = r["column"].as_str().unwrap();
        let sql_type = sql_type_from_keyword(r["sql_type"].as_str().unwrap());
        let samples: Vec<Vec<u8>> = r["samples"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().as_bytes().to_vec())
            .collect();

        let rules = classify_column(name, &sql_type, &samples, &Models::rules_only());
        let with_model = classify_column(name, &sql_type, &samples, &Models::embedded());
        assert!(
            with_model.score >= rules.score,
            "{name}: the model lowered a score"
        );

        all_rules.add(gold, &rules);
        all_model.add(gold, &with_model);
        if VALIDATION_SCHEMAS.contains(&r["schema"].as_str().unwrap()) {
            val_rules.add(gold, &rules);
            val_model.add(gold, &with_model);
        }
    }

    print(
        "Validation schemas (never seen in training)",
        &val_rules,
        &val_model,
    );
    print(
        "Whole corpus (rules: fair; model: has seen most of it)",
        &all_rules,
        &all_model,
    );
}
