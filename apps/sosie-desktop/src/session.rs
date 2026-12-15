//! One opened document and the decisions about it: what was detected, what
//! the user unchecked or added, and the export.
//!
//! Everything here is independent of the UI and tested headless.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;

use anyhow::{Context, Result};
use sosie::dump::SqlType;
use sosie::scan::{self, Models, dict};
use sosie::text::redact::{Mapping, Mode};
use sosie::text::{self, EntityModel, Lang, PiiKind, Redactor, Source, Span};

use crate::document::{Document, Edit, Format};
use crate::pdf::render::{Area, Pages};

/// A distinct value found in the document with all its occurrences, or a
/// whole CSV column.
#[derive(Debug, Clone)]
pub struct Entry {
    pub kind: PiiKind,
    /// The value as first seen; for a column, its header.
    pub text: String,
    pub occurrences: usize,
    /// Replaced on export. Unchecking it keeps every occurrence as is.
    pub enabled: bool,
    /// Added by the user, not detected.
    pub manual: bool,
    pub source: Source,
    /// A whole CSV column (its index), masked cell by cell.
    pub column: Option<usize>,
    /// Why the column was flagged (`name + content (5/5 emails)`).
    pub reason: Option<String>,
    /// Flagged with moderate confidence: worth a look before exporting.
    pub to_check: bool,
}

/// What groups occurrences into one entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// One value: case and accents don't make two values.
    Value(PiiKind, String),
    /// Every cell of a CSV column.
    Column(usize),
}

/// A CSV column masked as a whole.
#[derive(Debug, Clone)]
struct MaskedColumn {
    header: String,
    reason: String,
    to_check: bool,
}

/// A piece of a paragraph for the preview: plain text, or an occurrence of an
/// entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub text: String,
    pub entry: Option<usize>,
}

/// What the export did.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSummary {
    pub replaced: usize,
    pub values: usize,
}

pub struct Session {
    pub document: Document,
    spans: Vec<Vec<Span>>,
    /// Entry index of each span, parallel to `spans`.
    span_entries: Vec<Vec<usize>>,
    pub entries: Vec<Entry>,
    /// Whether a NER model took part in the detection.
    pub with_model: bool,
    /// For each paragraph (CSV cell), the masked column it belongs to.
    column_of: Vec<Option<usize>>,
    masked_columns: HashMap<usize, MaskedColumn>,
}

fn value_key(kind: PiiKind, value: &str) -> Key {
    let folded = dict::fold(value);
    Key::Value(
        kind,
        folded.split_whitespace().collect::<Vec<_>>().join(" "),
    )
}

/// At most this many values of a column feed its classification (as `init`).
const COLUMN_SAMPLES: usize = 200;

/// The span kind of a sosie preset suggested for a column.
fn kind_of_preset(preset: &str) -> PiiKind {
    match preset {
        "email" => PiiKind::Email,
        "phone" => PiiKind::Phone,
        "first_name" | "last_name" | "full_name" => PiiKind::Person,
        "city" => PiiKind::Location,
        "address_line" => PiiKind::Address,
        "postcode" => PiiKind::Postcode,
        "iban" => PiiKind::Iban,
        "bic" => PiiKind::Bic,
        "ip" => PiiKind::Ip,
        "siren" => PiiKind::Siren,
        "siret" => PiiKind::Siret,
        "vat" => PiiKind::Vat,
        // Birth dates, secrets, hashed identifiers: a neutral label.
        _ => PiiKind::Other,
    }
}

/// A SQL-like type for a CSV column, from its values: the column model was
/// trained with the declared type of database columns.
fn infer_type(values: &[&str]) -> SqlType {
    let all = |pred: &dyn Fn(&str) -> bool| !values.is_empty() && values.iter().all(|v| pred(v));
    let is_int = |v: &str| {
        let v = v.strip_prefix('-').unwrap_or(v);
        !v.is_empty() && v.len() <= 9 && v.bytes().all(|c| c.is_ascii_digit())
    };
    let is_decimal = |v: &str| v.replace(',', ".").parse::<f64>().is_ok();
    let is_date = |v: &str| {
        let b = v.as_bytes();
        let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
        (b.len() >= 10
            && digits(0..4)
            && b[4] == b'-'
            && digits(5..7)
            && b[7] == b'-'
            && digits(8..10))
            || (b.len() == 10
                && digits(0..2)
                && b[2] == b'/'
                && digits(3..5)
                && b[5] == b'/'
                && digits(6..10))
    };
    if all(&is_int) {
        SqlType::Int
    } else if all(&is_date) {
        if values.iter().any(|v| v.len() > 10) {
            SqlType::DateTime
        } else {
            SqlType::Date
        }
    } else if all(&is_decimal) {
        SqlType::Decimal
    } else if values.iter().map(|v| v.len()).sum::<usize>() / values.len().max(1) > 80 {
        SqlType::Text
    } else {
        SqlType::Char
    }
}

/// At most this many values of a column go through the NER model one by one.
const NER_COLUMN_SAMPLES: usize = 50;

/// A column of short values the rules don't recognize (`Eddy`, `Edouard`,
/// opaque header): the NER model reads each value alone. When most values are
/// mostly a person, an organization or a place, the column is that kind.
fn ner_column(model: &dyn EntityModel, values: &[&str]) -> Result<Option<(PiiKind, String)>> {
    let sample: Vec<&str> = values
        .iter()
        .copied()
        .filter(|v| v.chars().any(char::is_alphabetic))
        .take(NER_COLUMN_SAMPLES)
        .collect();
    // Numbers, codes and dates are not names.
    if sample.len() * 2 < values.len().min(NER_COLUMN_SAMPLES) || sample.is_empty() {
        return Ok(None);
    }
    let mut counts: HashMap<PiiKind, usize> = HashMap::new();
    for v in &sample {
        let spans = model.find(v)?;
        let mut covered: HashMap<PiiKind, usize> = HashMap::new();
        for s in &spans {
            *covered.entry(s.kind).or_default() += s.len();
        }
        let letters = v.chars().filter(|c| !c.is_whitespace()).count().max(1);
        if let Some((kind, _)) = covered
            .into_iter()
            .filter(|(_, n)| n * 2 >= letters)
            .max_by_key(|(_, n)| *n)
        {
            *counts.entry(kind).or_default() += 1;
        }
    }
    let Some((kind, n)) = counts.into_iter().max_by_key(|(_, n)| *n) else {
        return Ok(None);
    };
    if n * 2 < sample.len() {
        return Ok(None);
    }
    let what = match kind {
        PiiKind::Person => "personnes",
        PiiKind::Organization => "organisations",
        _ => "lieux",
    };
    Ok(Some((
        kind,
        format!("IA locale ({what} : {n}/{})", sample.len()),
    )))
}

/// Sentences rather than values: NER runs only there (it costs ~1 ms per cell).
fn looks_like_prose(values: &[&str]) -> bool {
    if values.is_empty() {
        return false;
    }
    let spaced = values.iter().filter(|v| v.contains(' ')).count();
    let avg = values.iter().map(|v| v.len()).sum::<usize>() / values.len();
    spaced * 2 >= values.len() && avg >= 20
}

impl Session {
    /// Detects the personal data of `document`: rules, plus `model` when given.
    pub fn analyze(document: Document, model: Option<&dyn EntityModel>) -> Result<Session> {
        if document.format == Format::Csv {
            return Self::analyze_table(document, model);
        }
        let spans = text::detect_document(&document.paragraphs, model)?;
        let n = spans.len();
        let mut session = Session {
            document,
            spans,
            span_entries: Vec::new(),
            entries: Vec::new(),
            with_model: model.is_some(),
            column_of: vec![None; n],
            masked_columns: HashMap::new(),
        };
        session.reindex(&HashMap::new());
        Ok(session)
    }

    /// A CSV file: each column is classified like a database column by sosie
    /// (header name, content, embedded column model, and inside prose). A
    /// sensitive column is masked as a whole; the others are searched cell by
    /// cell, with the NER model on prose columns only.
    fn analyze_table(document: Document, model: Option<&dyn EntityModel>) -> Result<Session> {
        let table = document
            .table()
            .expect("a CSV document has a table")
            .clone();
        let cells = &document.paragraphs;
        let mut spans: Vec<Vec<Span>> = vec![Vec::new(); cells.len()];
        let mut column_of = vec![None; cells.len()];
        let mut masked_columns = HashMap::new();
        let models = match model {
            Some(m) => Models::embedded().with_text(m),
            None => Models::embedded(),
        };

        for column in 0..table.columns {
            let header = table
                .cell(0, column)
                .map(|i| cells[i].trim().to_string())
                .unwrap_or_default();
            let indices: Vec<usize> = (1..table.rows.len())
                .filter_map(|row| table.cell(row, column))
                .collect();
            let values: Vec<&str> = indices
                .iter()
                .map(|&i| cells[i].trim())
                .filter(|v| !v.is_empty())
                .collect();
            let samples: Vec<Vec<u8>> = values
                .iter()
                .take(COLUMN_SAMPLES)
                .map(|v| v.as_bytes().to_vec())
                .collect();
            let sample_values: Vec<&str> = values.iter().take(COLUMN_SAMPLES).copied().collect();
            let sql_type = infer_type(&sample_values);
            let class = scan::classify_column(&header, &sql_type, &samples, &models);

            let prose = looks_like_prose(&sample_values);
            let masked = if class.is_review()
                && let Some(preset) = class.preset
            {
                Some((
                    kind_of_preset(preset),
                    class.score as f32,
                    class.reason.clone(),
                    !class.is_mandatory(),
                ))
            } else if !prose && let Some(m) = model {
                ner_column(m, &sample_values)?.map(|(kind, reason)| (kind, 0.7, reason, true))
            } else {
                None
            };
            if let Some((kind, score, reason, to_check)) = masked {
                for &i in &indices {
                    let cell = &cells[i];
                    let trimmed = cell.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let start = cell.len() - cell.trim_start().len();
                    spans[i] = vec![Span::new(
                        start,
                        start + trimmed.len(),
                        kind,
                        score,
                        Source::Rule,
                    )];
                    column_of[i] = Some(column);
                }
                masked_columns.insert(
                    column,
                    MaskedColumn {
                        header: if header.is_empty() {
                            format!("Colonne {}", column + 1)
                        } else {
                            header
                        },
                        to_check,
                        reason,
                    },
                );
            } else {
                let cell_model = if prose { model } else { None };
                for &i in &indices {
                    spans[i] = text::detect(&cells[i], cell_model)?;
                }
            }
        }

        let mut session = Session {
            document,
            spans,
            span_entries: Vec::new(),
            entries: Vec::new(),
            with_model: model.is_some(),
            column_of,
            masked_columns,
        };
        session.reindex(&HashMap::new());
        Ok(session)
    }

    fn key_of(&self, paragraph: usize, span: &Span) -> Key {
        match self.column_of.get(paragraph).copied().flatten() {
            Some(column) => Key::Column(column),
            None => value_key(span.kind, span.text(&self.document.paragraphs[paragraph])),
        }
    }

    /// Rebuilds entries from spans, keeping `previous` decisions (enabled,
    /// manual) by value or column.
    fn reindex(&mut self, previous: &HashMap<Key, (bool, bool)>) {
        let mut index: HashMap<Key, usize> = HashMap::new();
        let mut entries: Vec<Entry> = Vec::new();
        let mut span_entries = Vec::with_capacity(self.spans.len());
        for (p, spans) in self.spans.iter().enumerate() {
            let para = &self.document.paragraphs[p];
            let mut ids = Vec::with_capacity(spans.len());
            for s in spans {
                let key = self.key_of(p, s);
                let id = *index.entry(key.clone()).or_insert_with(|| {
                    let (enabled, manual) = previous.get(&key).copied().unwrap_or((true, false));
                    let column = match &key {
                        Key::Column(c) => self.masked_columns.get(c).map(|m| (*c, m)),
                        Key::Value(..) => None,
                    };
                    entries.push(Entry {
                        kind: s.kind,
                        text: column
                            .map_or_else(|| s.text(para).to_string(), |(_, m)| m.header.clone()),
                        occurrences: 0,
                        enabled,
                        manual,
                        source: s.source,
                        column: column.map(|(c, _)| c),
                        reason: column.map(|(_, m)| m.reason.clone()),
                        to_check: column.is_some_and(|(_, m)| m.to_check),
                    });
                    entries.len() - 1
                });
                entries[id].occurrences += 1;
                ids.push(id);
            }
            span_entries.push(ids);
        }
        self.entries = entries;
        self.span_entries = span_entries;
    }

    fn entry_key(e: &Entry) -> Key {
        match e.column {
            Some(c) => Key::Column(c),
            None => value_key(e.kind, &e.text),
        }
    }

    fn decisions(&self) -> HashMap<Key, (bool, bool)> {
        self.entries
            .iter()
            .map(|e| (Self::entry_key(e), (e.enabled, e.manual)))
            .collect()
    }

    pub fn set_enabled(&mut self, entry: usize, enabled: bool) {
        if let Some(e) = self.entries.get_mut(entry) {
            e.enabled = enabled;
        }
    }

    /// Adds every whole-word occurrence of `value` not already covered, as
    /// `kind`. Returns how many were added.
    pub fn add_manual(&mut self, value: &str, kind: PiiKind) -> usize {
        let value = value.trim();
        if value.is_empty() {
            return 0;
        }
        let mut added = 0;
        for (para, spans) in self.document.paragraphs.iter().zip(&mut self.spans) {
            for (i, m) in para.match_indices(value) {
                let candidate = Span::new(i, i + m.len(), kind, 1.0, Source::Rule);
                let whole_word = para[..i]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric())
                    && para[i + m.len()..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric());
                if whole_word && !spans.iter().any(|s| s.overlaps(&candidate)) {
                    spans.push(candidate);
                    added += 1;
                }
            }
            spans.sort_by_key(|s| s.start);
        }
        let mut decisions = self.decisions();
        decisions.insert(value_key(kind, value), (true, true));
        self.reindex(&decisions);
        added
    }

    /// Removes an entry added by hand (detected ones are only unchecked).
    pub fn remove_manual(&mut self, entry: usize) {
        let Some(e) = self.entries.get(entry).filter(|e| e.manual) else {
            return;
        };
        for (spans, ids) in self.spans.iter_mut().zip(&self.span_entries) {
            let mut i = 0;
            spans.retain(|_| {
                let keep = ids[i] != entry;
                i += 1;
                keep
            });
        }
        let mut decisions = self.decisions();
        decisions.remove(&Self::entry_key(e));
        self.reindex(&decisions);
    }

    /// Paragraphs cut into plain text and entry occurrences, for the preview.
    pub fn segments(&self) -> Vec<Vec<Segment>> {
        (0..self.document.paragraphs.len())
            .map(|p| self.segments_of(p))
            .collect()
    }

    /// One paragraph (or CSV cell) cut into plain text and entry occurrences.
    pub fn segments_of(&self, paragraph: usize) -> Vec<Segment> {
        let para = &self.document.paragraphs[paragraph];
        let mut out = Vec::new();
        let mut at = 0;
        for (s, &id) in self.spans[paragraph]
            .iter()
            .zip(&self.span_entries[paragraph])
        {
            if s.start > at {
                out.push(Segment {
                    text: para[at..s.start].to_string(),
                    entry: None,
                });
            }
            out.push(Segment {
                text: s.text(para).to_string(),
                entry: Some(id),
            });
            at = s.end;
        }
        if at < para.len() || out.is_empty() {
            out.push(Segment {
                text: para[at..].to_string(),
                entry: None,
            });
        }
        out
    }

    /// The entries seen on a page of a PDF, and where: one area per line.
    pub fn highlights(&self, page: usize, pages: &Pages) -> Vec<(usize, Area)> {
        let Some(pdf) = self.document.pdf() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (p, text) in self.document.paragraphs.iter().enumerate() {
            if pdf.page_of(p) != Some(page) {
                continue;
            }
            for (s, &id) in self.spans[p].iter().zip(&self.span_entries[p]) {
                let boxes = pdf.boxes(p, text, s.start..s.end);
                out.extend(
                    boxes
                        .into_iter()
                        .filter_map(|b| Some((id, pages.area(page, b)?))),
                );
            }
        }
        out
    }

    /// The replacements of the enabled entries, and the replacement table.
    pub fn edits(&self, mode: Mode) -> (Vec<Vec<Edit>>, Vec<Mapping>) {
        let mut redactor = Redactor::new(mode);
        redactor.prepare(
            self.active()
                .filter(|(_, s, _)| s.kind == PiiKind::Person)
                .map(|(para, s, _)| s.text(para)),
        );
        let edits = self
            .document
            .paragraphs
            .iter()
            .zip(self.spans.iter().zip(&self.span_entries))
            .map(|(para, (spans, ids))| {
                spans
                    .iter()
                    .zip(ids)
                    .filter(|(_, id)| self.entries[**id].enabled)
                    .map(|(s, _)| Edit {
                        start: s.start,
                        end: s.end,
                        replacement: redactor.replacement(s.kind, s.text(para)),
                    })
                    .collect()
            })
            .collect();
        (edits, redactor.mappings().to_vec())
    }

    /// Enabled spans with their paragraph, in document order.
    fn active(&self) -> impl Iterator<Item = (&str, &Span, usize)> {
        self.document
            .paragraphs
            .iter()
            .zip(self.spans.iter().zip(&self.span_entries))
            .flat_map(|(para, (spans, ids))| {
                spans
                    .iter()
                    .zip(ids)
                    .map(move |(s, &id)| (para.as_str(), s, id))
            })
            .filter(|(_, _, id)| self.entries[*id].enabled)
    }

    /// Writes the redacted copy to `out`. With `mapping`, also writes the
    /// replacement table there (a re-identification key: keep it apart).
    pub fn export(&self, mode: Mode, out: &Path, mapping: Option<&Path>) -> Result<ExportSummary> {
        let (edits, table) = self.edits(mode);
        self.document.write(&edits, out)?;
        if let Some(path) = mapping {
            write_mapping(&table, path)?;
        }
        Ok(ExportSummary {
            replaced: edits.iter().map(Vec::len).sum(),
            values: table.len(),
        })
    }

    /// Counts of enabled entries per kind, for the summary.
    pub fn counts(&self) -> Vec<(PiiKind, usize)> {
        let mut counts: HashMap<PiiKind, usize> = HashMap::new();
        for e in self.entries.iter().filter(|e| e.enabled) {
            *counts.entry(e.kind).or_default() += 1;
        }
        let mut out: Vec<(PiiKind, usize)> = counts.into_iter().collect();
        out.sort();
        out
    }
}

/// A fresh random key for realistic fakes: two exports of the same session
/// agree, two sessions don't.
pub fn random_key() -> Vec<u8> {
    let state = RandomState::new();
    (0..4u64)
        .flat_map(|i| state.hash_one(i).to_le_bytes())
        .collect()
}

/// Label mode in the language of the document's labels.
pub fn labels(lang: Lang) -> Mode {
    Mode::Labels(lang)
}

/// `kind;replacement;original` lines, `;`-separated, quoted when needed.
fn write_mapping(table: &[Mapping], path: &Path) -> Result<()> {
    let quote = |s: &str| {
        if s.contains([';', '"', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut out = String::from("type;replacement;original\n");
    for m in table {
        out.push_str(&format!(
            "{};{};{}\n",
            m.kind.label(Lang::En),
            quote(&m.replacement),
            quote(&m.original)
        ));
    }
    std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Format;

    fn session(text: &str) -> Session {
        let doc = Document::from_bytes(Path::new("a.txt"), Format::Text, text.as_bytes().to_vec())
            .unwrap();
        Session::analyze(doc, None).unwrap()
    }

    fn render(s: &Session) -> String {
        let (edits, _) = s.edits(labels(Lang::Fr));
        String::from_utf8(s.document.render(&edits).unwrap()).unwrap()
    }

    #[test]
    fn entries_group_occurrences_and_can_be_unchecked() {
        let mut s = session(
            "Jean Dupont écrit à claire@exemple.fr.\n\nJEAN DUPONT relance claire@exemple.fr.",
        );
        let names: Vec<(PiiKind, &str, usize)> = s
            .entries
            .iter()
            .map(|e| (e.kind, e.text.as_str(), e.occurrences))
            .collect();
        assert_eq!(
            names,
            [
                (PiiKind::Person, "Jean Dupont", 2),
                (PiiKind::Email, "claire@exemple.fr", 2)
            ]
        );
        assert_eq!(
            render(&s),
            "[PERSONNE_1] écrit à [EMAIL_1].\n\n[PERSONNE_1] relance [EMAIL_1]."
        );
        s.set_enabled(1, false);
        assert_eq!(
            render(&s),
            "[PERSONNE_1] écrit à claire@exemple.fr.\n\n[PERSONNE_1] relance claire@exemple.fr."
        );
    }

    #[test]
    fn manual_entries_cover_every_occurrence_and_keep_decisions() {
        let mut s =
            session("Le projet Zéphyr avance. Zéphyr sera livré, Zéphyrine non. jean@exemple.fr");
        s.set_enabled(0, false); // the email
        assert_eq!(s.add_manual("Zéphyr", PiiKind::Organization), 2);
        assert!(
            !s.entries
                .iter()
                .find(|e| e.kind == PiiKind::Email)
                .unwrap()
                .enabled
        );
        assert_eq!(
            render(&s),
            "Le projet [ORGANISATION_1] avance. [ORGANISATION_1] sera livré, Zéphyrine non. jean@exemple.fr"
        );
        let manual = s.entries.iter().position(|e| e.manual).unwrap();
        s.remove_manual(manual);
        assert!(s.entries.iter().all(|e| !e.manual));
        assert!(render(&s).contains("Le projet Zéphyr avance"));
    }

    #[test]
    fn other_values_get_a_neutral_label() {
        let mut s = session("Dossier n° 2024-AB-118, voir aussi le dossier 2024-AB-118.");
        assert_eq!(s.add_manual("2024-AB-118", PiiKind::Other), 2);
        assert_eq!(
            render(&s),
            "Dossier n° [DONNEE_1], voir aussi le dossier [DONNEE_1]."
        );
    }

    fn csv_session(text: &str) -> Session {
        let doc = Document::from_bytes(Path::new("a.csv"), Format::Csv, text.as_bytes().to_vec())
            .unwrap();
        Session::analyze(doc, None).unwrap()
    }

    #[test]
    fn csv_sensitive_columns_are_masked_whole() {
        let mut s = csv_session(
            "id;email;nom;ville;commentaire;montant\n\
             1;claire.martin@exemple.fr;Claire Martin;Nantes;Rappeler au 06 12 34 56 78 svp;12,50\n\
             2;jean.dupont@exemple.fr;Jean Dupont;Lyon;RAS;8,00\n\
             3;claire.martin@exemple.fr;Claire Martin;Nantes;Livré;3,10\n",
        );
        let columns: Vec<(&str, PiiKind, usize)> = s
            .entries
            .iter()
            .filter(|e| e.column.is_some())
            .map(|e| (e.text.as_str(), e.kind, e.occurrences))
            .collect();
        assert_eq!(
            columns,
            [
                ("email", PiiKind::Email, 3),
                ("nom", PiiKind::Person, 3),
                ("ville", PiiKind::Location, 3)
            ]
        );
        // The phone inside the comment is a value entry, not a column.
        assert!(
            s.entries
                .iter()
                .any(|e| e.column.is_none() && e.kind == PiiKind::Phone)
        );
        assert_eq!(
            render(&s),
            "id;email;nom;ville;commentaire;montant\n\
             1;[EMAIL_1];[PERSONNE_1];[LIEU_1];Rappeler au [TELEPHONE_1] svp;12,50\n\
             2;[EMAIL_2];[PERSONNE_2];[LIEU_2];RAS;8,00\n\
             3;[EMAIL_1];[PERSONNE_1];[LIEU_1];Livré;3,10\n"
        );
        // Unchecking a column keeps all its cells.
        let city = s.entries.iter().position(|e| e.text == "ville").unwrap();
        s.set_enabled(city, false);
        assert!(render(&s).contains(";Nantes;"));
    }

    /// A stand-in NER: a few known first names are persons.
    struct FakeNer;
    impl EntityModel for FakeNer {
        fn find(&self, text: &str) -> Result<Vec<Span>> {
            Ok(["Zéphyrin", "Ysolde", "Taliesin"]
                .iter()
                .filter_map(|n| text.find(n).map(|i| (i, n.len())))
                .map(|(i, n)| Span::new(i, i + n, PiiKind::Person, 0.9, Source::Model))
                .collect())
        }
    }

    #[test]
    fn csv_name_column_with_opaque_header_found_by_the_model() {
        let doc = Document::from_bytes(
            Path::new("a.csv"),
            Format::Csv,
            "type;replacement\nZéphyrin;0606060606\nTaliesin VARGO;0101010101\nYsolde;0708097654\n"
                .as_bytes()
                .to_vec(),
        )
        .unwrap();
        let s = Session::analyze(doc, Some(&FakeNer)).unwrap();
        let col = s.entries.iter().find(|e| e.column == Some(0)).unwrap();
        assert_eq!(
            (col.kind, col.occurrences, col.to_check),
            (PiiKind::Person, 3, true)
        );
        assert_eq!(col.reason.as_deref(), Some("IA locale (personnes : 3/3)"));
        assert!(
            s.entries
                .iter()
                .any(|e| e.column == Some(1) && e.kind == PiiKind::Phone)
        );
    }

    #[test]
    fn csv_first_names_with_opaque_header_found_by_the_rules() {
        let s = csv_session(
            "type;tel\nEddy;0606060606\nMaxime LE JEUNE;0101010101\nEdouard;0708097654\n",
        );
        let col = s.entries.iter().find(|e| e.column == Some(0)).unwrap();
        assert_eq!((col.kind, col.occurrences), (PiiKind::Person, 3));
    }

    #[test]
    fn segments_rebuild_the_text() {
        let s = session("Appeler le 06 12 34 56 78 demain.");
        let segs = &s.segments()[0];
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[1].entry, Some(0));
        let joined: String = segs.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(joined, "Appeler le 06 12 34 56 78 demain.");
    }

    #[test]
    fn export_writes_the_copy_and_the_optional_mapping() {
        let dir = std::env::temp_dir().join("sosie-desktop-test-export");
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("lettre.txt");
        std::fs::write(&src, "M. Dupont; tél. 06 12 34 56 78").unwrap();
        let s = Session::analyze(Document::open(&src).unwrap(), None).unwrap();
        let out = s.document.default_output();
        let map = dir.join("lettre.mapping.csv");
        let summary = s.export(labels(Lang::Fr), &out, Some(&map)).unwrap();
        assert_eq!(
            summary,
            ExportSummary {
                replaced: 2,
                values: 2
            }
        );
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "M. [PERSONNE_1]; tél. [TELEPHONE_1]"
        );
        let table = std::fs::read_to_string(&map).unwrap();
        assert!(table.contains("PERSON;[PERSONNE_1];Dupont"), "{table}");
    }

    #[test]
    fn random_keys_differ() {
        assert_ne!(random_key(), random_key());
        assert_eq!(random_key().len(), 32);
    }
}
