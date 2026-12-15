//! [`Ner`] as a `sosie::text::EntityModel` (feature `sosie`): people, places
//! and organizations, merged with sosie's rules by `sosie::text::detect`.

use anyhow::Result;
use sosie::text::{EntityModel, PiiKind, Source, Span};

use crate::Ner;

/// Below this mean token probability, an entity is dropped.
pub const MIN_SCORE: f32 = 0.5;

/// The sosie kind of a model label (`PER`, `ORG`, `LOC`); other labels
/// (`DATE`, `MISC`…) are not personal data by themselves.
pub fn kind_of(label: &str) -> Option<PiiKind> {
    match label {
        "PER" | "PERSON" => Some(PiiKind::Person),
        "ORG" => Some(PiiKind::Organization),
        "LOC" | "GPE" => Some(PiiKind::Location),
        _ => None,
    }
}

impl EntityModel for Ner {
    fn find(&self, text: &str) -> Result<Vec<Span>> {
        Ok(self
            .predict(text)?
            .into_iter()
            .filter(|e| e.score >= MIN_SCORE)
            .filter_map(|e| {
                kind_of(&e.label)
                    .map(|kind| Span::new(e.start, e.end, kind, e.score, Source::Model))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_map_to_sosie_kinds() {
        assert_eq!(kind_of("PER"), Some(PiiKind::Person));
        assert_eq!(kind_of("LOC"), Some(PiiKind::Location));
        assert_eq!(kind_of("ORG"), Some(PiiKind::Organization));
        assert_eq!(kind_of("DATE"), None);
    }
}
