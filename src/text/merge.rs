//! Arbitration between overlapping spans, and propagation of names to their
//! repetitions.

use std::collections::BTreeSet;

use crate::scan::dict;

use super::{PiiKind, Source, Span};

/// Validated rules (checksum, strict shape) win over everything else.
fn rank(s: &Span) -> u8 {
    if s.source == Source::Rule && s.score >= 0.9 {
        2
    } else {
        1
    }
}

/// Keeps non-overlapping spans, sorted by position. On overlap: a validated rule
/// first, then the longest span, then a rule, then the highest score.
pub fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|s| !s.is_empty());
    spans.sort_by(|a, b| {
        rank(b)
            .cmp(&rank(a))
            .then(b.len().cmp(&a.len()))
            // Same extent: a rule names the kind more precisely (an address the
            // model calls a place).
            .then((b.source == Source::Rule).cmp(&(a.source == Source::Rule)))
            .then(b.score.total_cmp(&a.score))
            .then(a.start.cmp(&b.start))
    });
    let mut kept: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        if !kept.iter().any(|k| k.overlaps(&s)) {
            kept.push(s);
        }
    }
    kept.sort_by_key(|s| s.start);
    kept
}

/// A name to look for again: its text, kind, and the source and score of the
/// span it comes from.
#[derive(Debug, Clone)]
pub struct Needle {
    pub text: String,
    pub kind: PiiKind,
    pub source: Source,
    pub score: f32,
}

/// The names worth looking for again among `spans`: the whole span (`Acme
/// Corp`, `Jean Dupont`) and, for a person, their last name alone (`Dupont`).
pub fn needles(text: &str, spans: &[Span]) -> Vec<Needle> {
    let mut seen: BTreeSet<(String, PiiKind)> = BTreeSet::new();
    let mut out = Vec::new();
    let mut push = |t: &str, s: &Span| {
        if t.chars().count() >= 3 && seen.insert((t.to_string(), s.kind)) {
            out.push(Needle {
                text: t.to_string(),
                kind: s.kind,
                source: s.source,
                score: s.score,
            });
        }
    };
    for s in spans {
        if !matches!(
            s.kind,
            PiiKind::Person | PiiKind::Organization | PiiKind::Location
        ) {
            continue;
        }
        let whole = s.text(text);
        push(whole, s);
        if s.kind == PiiKind::Person
            && let Some((_, last)) = whole.rsplit_once(' ')
            && !dict::is_first_name(last)
        {
            push(last, s);
        }
    }
    out
}

/// Adds a span wherever a needle appears as a whole word and is not covered
/// yet. A model often tags a name the first time only.
pub fn propagate_needles(text: &str, spans: Vec<Span>, needles: &[Needle]) -> Vec<Span> {
    // Longest first: `Jean Dupont` must be matched before `Dupont` inside it.
    let mut needles: Vec<&Needle> = needles.iter().collect();
    needles.sort_by_key(|n| std::cmp::Reverse(n.text.len()));
    let mut all = spans;
    for n in needles {
        for (i, m) in text.match_indices(n.text.as_str()) {
            let candidate = Span::new(i, i + m.len(), n.kind, n.score, n.source);
            let whole_word = text[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric())
                && text[i + m.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric());
            if whole_word && !all.iter().any(|s| s.overlaps(&candidate)) {
                all.push(candidate);
            }
        }
    }
    all.sort_by_key(|s| s.start);
    all
}

/// [`propagate_needles`] with the needles of `spans` themselves.
pub fn propagate(text: &str, spans: Vec<Span>) -> Vec<Span> {
    let needles = needles(text, &spans);
    propagate_needles(text, spans, &needles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(start: usize, end: usize, kind: PiiKind, score: f32, source: Source) -> Span {
        Span::new(start, end, kind, score, source)
    }

    #[test]
    fn validated_rule_beats_longer_model_span() {
        let spans = merge(vec![
            s(0, 20, PiiKind::Organization, 0.99, Source::Model),
            s(5, 15, PiiKind::Iban, 0.99, Source::Rule),
        ]);
        assert_eq!(spans, [s(5, 15, PiiKind::Iban, 0.99, Source::Rule)]);
    }

    #[test]
    fn longest_wins_between_patterns_and_models() {
        let spans = merge(vec![
            s(3, 14, PiiKind::Person, 0.99, Source::Model),
            s(0, 20, PiiKind::Address, 0.8, Source::Rule),
            s(25, 30, PiiKind::Location, 0.9, Source::Model),
        ]);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].kind, PiiKind::Address);
        assert_eq!(spans[1].kind, PiiKind::Location);
    }

    #[test]
    fn same_extent_keeps_the_rule_kind() {
        let spans = merge(vec![
            s(0, 13, PiiKind::Location, 1.0, Source::Model),
            s(0, 13, PiiKind::Address, 0.8, Source::Rule),
        ]);
        assert_eq!(spans[0].kind, PiiKind::Address);
    }

    #[test]
    fn names_are_found_again_where_repeated() {
        let text = "Jean Dupont a signé. Dupont reviendra. Jean Dupont aussi. Dupontel non.";
        let spans = propagate(text, vec![s(0, 11, PiiKind::Person, 0.7, Source::Rule)]);
        let found: Vec<&str> = spans.iter().map(|s| s.text(text)).collect();
        assert_eq!(found, ["Jean Dupont", "Dupont", "Jean Dupont"]);
    }
}
