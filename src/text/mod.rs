//! Personal data **inside free text** (a sentence, a document, a `notes`
//! column), as opposed to [`crate::scan`] which classifies whole columns.
//!
//! [`detect`] returns [`Span`]s: byte ranges of the text with a [`PiiKind`].
//! Deterministic rules ([`rules`]) find what has a checkable shape (emails,
//! phones, IBAN, SIREN/SIRET, VAT, IP…) plus a few name and address patterns;
//! an optional [`EntityModel`] (a NER model, plugged by the caller) adds
//! people, places and organizations. [`redact`] then replaces the spans with
//! consistent labels (`[PERSONNE_1]`) or realistic fakes.
//!
//! sosie itself has no ML dependency: the model is any type implementing
//! [`EntityModel`] (see `crates/sosie-ner`, feature `sosie`).
//! Plan: `docs/ROADMAP_IA.md`, phase 0.

use anyhow::Result;

pub mod merge;
pub mod redact;
pub mod rules;

pub use redact::{Lang, Redactor};

/// A kind of personal data found in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PiiKind {
    Person,
    Organization,
    /// A place: a city, a region, a country (NER `LOC`, or a city after a postcode).
    Location,
    /// A street address (`12 rue de la Paix`).
    Address,
    Postcode,
    Email,
    Phone,
    Iban,
    Bic,
    Ip,
    Siren,
    Siret,
    Vat,
    /// Anything else the user wants hidden (a file number, a project name…).
    /// Never detected: added by hand.
    Other,
}

impl PiiKind {
    pub const ALL: [PiiKind; 14] = [
        PiiKind::Person,
        PiiKind::Organization,
        PiiKind::Location,
        PiiKind::Address,
        PiiKind::Postcode,
        PiiKind::Email,
        PiiKind::Phone,
        PiiKind::Iban,
        PiiKind::Bic,
        PiiKind::Ip,
        PiiKind::Siren,
        PiiKind::Siret,
        PiiKind::Vat,
        PiiKind::Other,
    ];

    /// The label used in replacements: `PERSONNE` / `PERSON`.
    pub fn label(self, lang: Lang) -> &'static str {
        use PiiKind::*;
        match (self, lang) {
            (Person, Lang::Fr) => "PERSONNE",
            (Person, Lang::En) => "PERSON",
            (Organization, Lang::Fr) => "ORGANISATION",
            (Organization, Lang::En) => "ORGANIZATION",
            (Location, Lang::Fr) => "LIEU",
            (Location, Lang::En) => "LOCATION",
            (Address, Lang::Fr) => "ADRESSE",
            (Address, Lang::En) => "ADDRESS",
            (Postcode, Lang::Fr) => "CODE_POSTAL",
            (Postcode, Lang::En) => "POSTCODE",
            (Email, _) => "EMAIL",
            (Phone, Lang::Fr) => "TELEPHONE",
            (Phone, Lang::En) => "PHONE",
            (Iban, _) => "IBAN",
            (Bic, _) => "BIC",
            (Ip, _) => "IP",
            (Siren, _) => "SIREN",
            (Siret, _) => "SIRET",
            (Vat, Lang::Fr) => "TVA",
            (Vat, Lang::En) => "VAT",
            (Other, Lang::Fr) => "DONNEE",
            (Other, Lang::En) => "DATA",
        }
    }

    /// The sosie preset generating a realistic fake of this kind, if any.
    pub fn preset(self) -> Option<&'static str> {
        use PiiKind::*;
        match self {
            Person => Some("full_name"),
            Organization => None,
            Location => Some("city"),
            Address => Some("address_line"),
            Postcode => Some("postcode"),
            Email => Some("email"),
            Phone => Some("phone"),
            Iban => Some("iban"),
            Bic => Some("bic"),
            Ip => Some("ip"),
            Siren => Some("siren"),
            Siret => Some("siret"),
            Vat => Some("vat"),
            Other => None,
        }
    }
}

/// Who found a span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Rule,
    Model,
}

/// A piece of personal data: `text[start..end]`, byte offsets on `char`
/// boundaries.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: PiiKind,
    /// Confidence in `0..=1`. Validated rules (checksum, strict shape) give
    /// `>= 0.9`; name and address patterns and models give less or vary.
    pub score: f32,
    pub source: Source,
}

impl Span {
    pub fn new(start: usize, end: usize, kind: PiiKind, score: f32, source: Source) -> Self {
        Span {
            start,
            end,
            kind,
            score,
            source,
        }
    }

    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    pub fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// The covered text.
    pub fn text<'t>(&self, text: &'t str) -> &'t str {
        &text[self.start..self.end]
    }
}

/// A model finding entities in a text (typically NER: people, places,
/// organizations). Implemented outside sosie, which never depends on an ML
/// runtime. Returned spans should use [`Source::Model`].
pub trait EntityModel {
    fn find(&self, text: &str) -> Result<Vec<Span>>;
}

/// Finds the personal data of `text`: rules, plus `model` when given, merged
/// into non-overlapping spans sorted by position. Names found once are also
/// found where they are repeated (`Jean Dupont`, then `Dupont`).
pub fn detect(text: &str, model: Option<&dyn EntityModel>) -> Result<Vec<Span>> {
    let mut spans = rules::find(text);
    if let Some(model) = model {
        spans.extend(
            model
                .find(text)?
                .into_iter()
                .filter(|s| s.start < s.end && s.end <= text.len()),
        );
    }
    let spans = merge::merge(spans);
    Ok(merge::propagate(text, spans))
}

/// [`detect`] over the parts of one document (paragraphs, cells): a name found
/// in one part is also found where it is repeated in the others.
pub fn detect_document<S: AsRef<str>>(
    parts: &[S],
    model: Option<&dyn EntityModel>,
) -> Result<Vec<Vec<Span>>> {
    let mut found = Vec::with_capacity(parts.len());
    let mut needles = Vec::new();
    for part in parts {
        let part = part.as_ref();
        let spans = detect(part, model)?;
        needles.extend(merge::needles(part, &spans));
        found.push(spans);
    }
    Ok(parts
        .iter()
        .zip(found)
        .map(|(part, spans)| merge::propagate_needles(part.as_ref(), spans, &needles))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeNer;

    impl EntityModel for FakeNer {
        fn find(&self, text: &str) -> Result<Vec<Span>> {
            Ok(text
                .match_indices("Acme")
                .map(|(i, m)| Span::new(i, i + m.len(), PiiKind::Organization, 0.9, Source::Model))
                .collect())
        }
    }

    #[test]
    fn detect_merges_rules_and_model() {
        let text = "Écrire à jean@acme.fr chez Acme.";
        let spans = detect(text, Some(&FakeNer)).unwrap();
        let found: Vec<(&str, PiiKind)> = spans.iter().map(|s| (s.text(text), s.kind)).collect();
        assert_eq!(
            found,
            [
                ("jean@acme.fr", PiiKind::Email),
                ("Acme", PiiKind::Organization)
            ]
        );
    }

    #[test]
    fn detect_without_model_uses_rules_only() {
        let spans = detect("Contact : 06 12 34 56 78", None).unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].kind, PiiKind::Phone);
    }
}
