//! Deterministic detection inside a text. Each finder cuts candidates out of
//! the text and checks them with the validators `scan` already uses on whole
//! values (Luhn, IBAN mod 97, French VAT key…), so a span is only reported
//! when its shape is right, not merely because it "looks like" a number.
//!
//! Every pattern is ASCII-anchored: offsets found on ASCII bytes are always
//! `char` boundaries of the UTF-8 text.

use crate::presets;
use crate::scan::{self, dict};

use super::{PiiKind, Source, Span};

/// Score of a span whose shape or checksum was validated.
const VALIDATED: f32 = 0.95;
/// Score of a pattern without checksum (civility + name, street address…).
const PATTERN: f32 = 0.8;
/// Score of a known first name followed by a capitalized word.
const DICTIONARY: f32 = 0.7;

/// Runs every rule. Spans may overlap: [`super::merge::merge`] arbitrates.
pub fn find(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    emails(text, &mut out);
    phones(text, &mut out);
    ibans(text, &mut out);
    bics(text, &mut out);
    vats(text, &mut out);
    siren_siret(text, &mut out);
    ips(text, &mut out);
    postcode_city(text, &mut out);
    addresses(text, &mut out);
    persons(text, &mut out);
    out
}

fn span(start: usize, end: usize, kind: PiiKind, score: f32) -> Span {
    Span::new(start, end, kind, score, Source::Rule)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// No letter, digit or `_` right before `i`.
fn boundary_before(text: &str, i: usize) -> bool {
    text[..i]
        .chars()
        .next_back()
        .is_none_or(|c| !is_word_char(c))
}

/// No letter, digit or `_` right after `i`.
fn boundary_after(text: &str, i: usize) -> bool {
    text[i..].chars().next().is_none_or(|c| !is_word_char(c))
}

/// `keyword` (lowercase ASCII) appears in the `window` bytes before `i`, on the
/// same line.
fn context_before(text: &str, i: usize, window: usize, keywords: &[&str]) -> bool {
    let mut from = i.saturating_sub(window);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let before = &text[from..i];
    let line = before.rsplit('\n').next().unwrap_or(before).to_lowercase();
    keywords.iter().any(|k| line.contains(k))
}

// ---------------------------------------------------------------------------
// Emails
// ---------------------------------------------------------------------------

fn emails(text: &str, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    for (at, _) in text.match_indices('@') {
        let mut start = at;
        while start > 0 && local(b[start - 1]) {
            start -= 1;
        }
        while start < at && b[start] == b'.' {
            start += 1;
        }
        let mut end = at + 1;
        while end < b.len() && domain(b[end]) {
            end += 1;
        }
        while end > at + 1 && matches!(b[end - 1], b'.' | b'-') {
            end -= 1;
        }
        if start == at || !boundary_before(text, start) || !boundary_after(text, end) {
            continue;
        }
        let tld = text[at + 1..end].rsplit('.').next().unwrap_or("");
        if tld.len() >= 2
            && tld.bytes().all(|c| c.is_ascii_alphabetic())
            && scan::is_email(&text[start..end])
        {
            out.push(span(start, end, PiiKind::Email, 0.99));
        }
    }
}

// ---------------------------------------------------------------------------
// Phones
// ---------------------------------------------------------------------------

fn phones(text: &str, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let starts = b[i] == b'+' || b[i] == b'0';
        if starts
            && boundary_before(text, i)
            && (i == 0 || b[i - 1] != b'+')
            && let Some(end) = phone_at(text, i)
        {
            out.push(span(i, end, PiiKind::Phone, VALIDATED));
            i = end;
            continue;
        }
        i += 1;
    }
}

/// A phone number starting at `i`: national French (`06 12 34 56 78`,
/// `06.12.34.56.78`) or international (`+33 6 12 34 56 78`, `+33 (0)6…`,
/// `+44 20 7946 0958`). Returns its end.
fn phone_at(text: &str, i: usize) -> Option<usize> {
    let b = text.as_bytes();
    let international = b[i] == b'+';
    let mut j = if international { i + 1 } else { i };
    let max = if international { 15 } else { 10 };
    let mut digits = Vec::new();
    let mut end = None;
    while j < b.len() && digits.len() < max {
        let c = b[j];
        if c.is_ascii_digit() {
            digits.push(c);
            j += 1;
            end = Some(j);
        } else if international && text[j..].starts_with("(0)") {
            // `+33 (0)6…`: the trunk 0 is not dialed.
            j += 3;
        } else if (b" .-".contains(&c)
            && j + 1 < b.len()
            && b[j + 1].is_ascii_digit()
            && end == Some(j))
            || (c == b' ' && text[j..].starts_with(" (0)"))
        {
            // A single separator between digit groups, or before `(0)`.
            j += 1;
        } else {
            break;
        }
    }
    let end = end?;
    // A longer digit run is something else (an account number, an IBAN part).
    if text[end..].starts_with(|c: char| c.is_ascii_digit()) || !boundary_after(text, end) {
        return None;
    }
    let valid = if international {
        if digits.starts_with(b"33") {
            digits.len() == 11
        } else {
            (8..=15).contains(&digits.len())
        }
    } else {
        digits.len() == 10 && digits[0] == b'0' && digits[1] != b'0'
    };
    valid.then_some(end)
}

// ---------------------------------------------------------------------------
// IBAN, BIC, VAT, SIREN/SIRET
// ---------------------------------------------------------------------------

/// Alphanumeric run starting at `i`, single spaces allowed between groups.
/// Returns the byte ends of each group and the compact length up to it.
fn grouped_run(b: &[u8], i: usize, accept: impl Fn(u8) -> bool, max: usize) -> Vec<(usize, usize)> {
    let mut ends = Vec::new();
    let mut j = i;
    let mut count = 0;
    while j < b.len() && count < max {
        if accept(b[j]) {
            count += 1;
            j += 1;
            if j == b.len() || !accept(b[j]) {
                ends.push((j, count));
            }
        } else if b[j] == b' ' && j > i && j + 1 < b.len() && accept(b[j + 1]) && accept(b[j - 1]) {
            j += 1;
        } else {
            break;
        }
    }
    ends
}

fn ibans(text: &str, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    for i in 0..b.len().saturating_sub(15) {
        if !(b[i].is_ascii_uppercase()
            && b[i + 1].is_ascii_uppercase()
            && b[i + 2].is_ascii_digit()
            && b[i + 3].is_ascii_digit()
            && boundary_before(text, i))
        {
            continue;
        }
        let groups = grouped_run(b, i, |c| c.is_ascii_alphanumeric(), 34);
        let found = groups.iter().rev().find(|&&(end, count)| {
            (15..=34).contains(&count) && boundary_after(text, end) && scan::is_iban(&text[i..end])
        });
        if let Some(&(end, _)) = found {
            out.push(span(i, end, PiiKind::Iban, 0.99));
        }
    }
}

fn bics(text: &str, out: &mut Vec<Span>) {
    for (start, word) in words(text) {
        let w = word.as_bytes();
        let shaped = (w.len() == 8 || w.len() == 11)
            && w[..6].iter().all(u8::is_ascii_uppercase)
            && w[6..]
                .iter()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        // An 8-letter uppercase word is often just a word: require `BIC`/`SWIFT` nearby.
        if shaped && context_before(text, start, 30, &["bic", "swift"]) {
            out.push(span(start, start + w.len(), PiiKind::Bic, VALIDATED));
        }
    }
}

fn vats(text: &str, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    for (i, _) in text.match_indices("FR") {
        if !boundary_before(text, i) {
            continue;
        }
        let groups = grouped_run(b, i + 2, |c| c.is_ascii_digit(), 11);
        let start_digits = if b.get(i + 2) == Some(&b' ') {
            i + 3
        } else {
            i + 2
        };
        let groups = if groups.is_empty() {
            grouped_run(b, start_digits, |c| c.is_ascii_digit(), 11)
        } else {
            groups
        };
        if let Some(&(end, 11)) = groups.last() {
            let compact: String = text[i..end]
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if boundary_after(text, end) && presets::vat_fr_is_valid(&compact) {
                out.push(span(i, end, PiiKind::Vat, 0.99));
            }
        }
    }
}

fn siren_siret(text: &str, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !(b[i].is_ascii_digit() && boundary_before(text, i)) || (i > 0 && b[i - 1] == b'+') {
            i += 1;
            continue;
        }
        let groups = grouped_run(b, i, |c| c.is_ascii_digit(), 14);
        let mut matched = None;
        for &(end, count) in groups.iter().rev() {
            if !boundary_after(text, end) {
                continue;
            }
            let compact: String = text[i..end]
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if count == 14 && presets::luhn_is_valid(&compact) {
                matched = Some((end, PiiKind::Siret));
                break;
            }
            // 1 nine-digit number in 10 passes Luhn by chance: require a keyword.
            if count == 9
                && presets::luhn_is_valid(&compact)
                && context_before(text, i, 40, &["siren", "siret", "rcs"])
            {
                matched = Some((end, PiiKind::Siren));
                break;
            }
        }
        match matched {
            Some((end, kind)) => {
                out.push(span(i, end, kind, VALIDATED));
                i = end;
            }
            None => i += 1,
        }
    }
}

// ---------------------------------------------------------------------------
// IP addresses
// ---------------------------------------------------------------------------

fn ips(text: &str, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !(b[i].is_ascii_hexdigit() || b[i] == b':') || !boundary_before(text, i) {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < b.len() && (b[end].is_ascii_hexdigit() || b[end] == b'.' || b[end] == b':') {
            end += 1;
        }
        while end > i && matches!(b[end - 1], b'.' | b':') && !text[i..end].ends_with("::") {
            end -= 1;
        }
        let candidate = &text[i..end];
        let v4 = candidate.bytes().filter(|&c| c == b'.').count() == 3 && scan::is_ip(candidate);
        let v6 = candidate.bytes().filter(|&c| c == b':').count() >= 2
            && candidate.parse::<std::net::Ipv6Addr>().is_ok();
        if (v4 || v6) && boundary_after(text, end) {
            out.push(span(i, end, PiiKind::Ip, VALIDATED));
            i = end;
        } else {
            i = end.max(i + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Words, names, addresses
// ---------------------------------------------------------------------------

/// Words made of letters, digits, `-` and `'` (inner only), with their offsets.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        let inner = (c == '-' || c == '\'' || c == '’') && start.is_some();
        if is_word_char(c) || inner {
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            out.push((s, &text[s..i]));
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    // A word never ends with a hyphen or an apostrophe.
    out.into_iter()
        .map(|(s, w)| (s, w.trim_end_matches(['-', '\'', '’'])))
        .filter(|(_, w)| !w.is_empty())
        .collect()
}

/// Capitalized words that start sentences or titles, never names on their own.
const NOT_NAMES: &[&str] = &[
    "le", "la", "les", "un", "une", "des", "du", "de", "et", "ou", "en", "au", "aux", "ce",
    "cette", "il", "elle", "nous", "vous", "ils", "elles", "je", "on", "the", "a", "an", "and",
    "or", "of", "in", "on", "at", "to", "for", "by", "with", "we", "you", "he", "she", "they",
    "it", "i", "dear", "cher", "chere", "bonjour", "hello", "merci", "thanks", "objet", "subject",
    "rue", "avenue", "street", "road",
];

/// `Dupont`, `Jean-Pierre`, `DUPONT`, `O'Neil`: a name-shaped word.
fn is_name_word(w: &str) -> bool {
    let mut chars = w.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let rest: Vec<char> = chars.collect();
    let letters = |c: &char| c.is_alphabetic() || matches!(c, '-' | '\'' | '’');
    first.is_uppercase()
        && !rest.is_empty()
        && rest.iter().all(letters)
        && (rest
            .iter()
            .all(|c| !c.is_alphabetic() || c.is_lowercase() || is_after_separator(w, *c))
            || rest.iter().all(|c| !c.is_alphabetic() || c.is_uppercase()))
        && !NOT_NAMES.contains(&dict::fold(w).as_str())
        && !CIVILITIES.contains(&w)
}

/// In `Jean-Pierre` or `O'Neil`, the letter after the separator is uppercase.
fn is_after_separator(w: &str, c: char) -> bool {
    w.contains(['-', '\'', '’']) && c.is_uppercase()
}

/// Words separated by a single space (or `-`) only: `Jean Dupont` but not
/// `Jean.\nDupont`.
fn adjacent(text: &str, a_end: usize, b_start: usize) -> bool {
    matches!(&text[a_end..b_start], " " | "\u{a0}")
}

/// Civilities introducing a name: `M. Dupont`, `Mme Claire Martin`, `Dr Smith`.
const CIVILITIES: &[&str] = &[
    "M",
    "Mme",
    "Mlle",
    "Mmes",
    "MM",
    "Monsieur",
    "Madame",
    "Mademoiselle",
    "Me",
    "Maître",
    "Dr",
    "Docteur",
    "Pr",
    "Professeur",
    "Mr",
    "Mrs",
    "Ms",
    "Miss",
    "Sir",
    "Prof",
];

fn persons(text: &str, out: &mut Vec<Span>) {
    let ws = words(text);
    let mut i = 0;
    while i < ws.len() {
        let (start, w) = ws[i];
        let w_end = start + w.len();

        // `M. Dupont`: civility (with an optional dot), then 1 to 3 names.
        if CIVILITIES.contains(&w) {
            let after = text[w_end..].strip_prefix('.').map_or(w_end, |_| w_end + 1);
            if let Some(&(n_start, _)) = ws.get(i + 1)
                && matches!(&text[after..n_start], " " | "\u{a0}")
            {
                let mut k = i + 1;
                let mut end = None;
                while k < ws.len() && k <= i + 3 && is_name_word(ws[k].1) {
                    if k > i + 1 && !adjacent(text, ws[k - 1].0 + ws[k - 1].1.len(), ws[k].0) {
                        break;
                    }
                    end = Some(ws[k].0 + ws[k].1.len());
                    k += 1;
                }
                if let Some(end) = end {
                    out.push(span(n_start, end, PiiKind::Person, PATTERN));
                    i = k;
                    continue;
                }
            }
        }

        // `Jean Dupont`, `Claire MARTIN`: a known first name, then 1 or 2 names.
        if is_name_word(w) && dict::is_first_name(w) {
            let mut k = i + 1;
            let mut end = None;
            while k < ws.len() && k <= i + 2 && is_name_word(ws[k].1) {
                if !adjacent(text, ws[k - 1].0 + ws[k - 1].1.len(), ws[k].0) {
                    break;
                }
                end = Some(ws[k].0 + ws[k].1.len());
                k += 1;
            }
            if let Some(end) = end {
                out.push(span(start, end, PiiKind::Person, DICTIONARY));
                i = k;
                continue;
            }
        }
        i += 1;
    }
}

/// `44000 Nantes`, `75008 PARIS CEDEX 08`: a French postcode followed by a known
/// city. Both are reported (postcode, then city as a [`PiiKind::Location`]).
fn postcode_city(text: &str, out: &mut Vec<Span>) {
    let ws = words(text);
    for (i, &(start, w)) in ws.iter().enumerate() {
        let five_digits = w.len() == 5 && w.bytes().all(|c| c.is_ascii_digit());
        if !five_digits
            || ws
                .get(i + 1)
                .is_none_or(|n| !adjacent(text, start + 5, n.0))
        {
            continue;
        }
        // Longest run of up to 4 words naming a known city.
        let city_start = ws[i + 1].0;
        let mut found = None;
        for k in (i + 1..ws.len().min(i + 5)).rev() {
            let end = ws[k].0 + ws[k].1.len();
            let candidate = &text[city_start..end];
            if !candidate.contains(['\n', ',', '.']) && dict::is_city(candidate) {
                found = Some(end);
                break;
            }
        }
        if let Some(end) = found {
            out.push(span(start, start + 5, PiiKind::Postcode, VALIDATED));
            out.push(span(city_start, end, PiiKind::Location, PATTERN));
        }
    }
}

/// Street types, lowercase and accent-folded, French then English.
const STREET_TYPES_FR: &[&str] = &[
    "rue",
    "avenue",
    "av",
    "boulevard",
    "bd",
    "bld",
    "chemin",
    "allee",
    "place",
    "impasse",
    "quai",
    "route",
    "cours",
    "square",
    "passage",
    "residence",
    "lotissement",
    "hameau",
    "villa",
    "sentier",
    "voie",
    "esplanade",
    "faubourg",
    "cite",
    "parvis",
    "promenade",
    "rond-point",
];
const STREET_TYPES_EN: &[&str] = &[
    "street",
    "st",
    "road",
    "rd",
    "avenue",
    "ave",
    "lane",
    "ln",
    "drive",
    "dr",
    "boulevard",
    "blvd",
    "way",
    "court",
    "ct",
    "place",
    "pl",
    "terrace",
    "close",
    "crescent",
    "square",
];

/// `12 rue de la Paix`, `3 bis, avenue Foch`, `221B Baker Street`.
fn addresses(text: &str, out: &mut Vec<Span>) {
    let ws = words(text);
    for (i, &(start, w)) in ws.iter().enumerate() {
        let digits = w.bytes().take_while(u8::is_ascii_digit).count();
        let number = (1..=4).contains(&digits)
            && w.len() - digits <= 1
            && w[digits..].bytes().all(|c| c.is_ascii_alphabetic());
        if !number || !boundary_before(text, start) {
            continue;
        }
        let mut k = i + 1;
        if ws
            .get(k)
            .is_some_and(|(_, n)| matches!(dict::fold(n).as_str(), "bis" | "ter"))
        {
            k += 1;
        }
        // Only spaces and one comma between the number and the street.
        let gap_ok = |a: usize, b: usize| {
            let gap = &text[a..b];
            gap.trim_start_matches(',').trim().is_empty() && !gap.contains('\n') && gap.len() <= 3
        };
        let Some(&(type_start, first)) = ws.get(k) else {
            continue;
        };
        if !gap_ok(ws[k - 1].0 + ws[k - 1].1.len(), type_start) {
            continue;
        }

        let end = if STREET_TYPES_FR.contains(&dict::fold(first).as_str()) {
            // French: type first, then the name up to punctuation (at most 6
            // words), ending on its last capitalized word or number: `rue de la
            // Paix`, `rue du 8 Mai 1945`, but not `3 cours de maths`.
            let mut end = None;
            let mut j = k + 1;
            while j < ws.len() && j <= k + 6 {
                let prev_end = ws[j - 1].0 + ws[j - 1].1.len();
                let gap = &text[prev_end..ws[j].0];
                if !(gap.trim().is_empty() && !gap.contains('\n') && gap.len() <= 2) {
                    break;
                }
                let word = ws[j].1;
                // A postcode starts the next part of the address.
                if word.len() == 5 && word.bytes().all(|c| c.is_ascii_digit()) {
                    break;
                }
                let number = word.bytes().all(|c| c.is_ascii_digit());
                if word.starts_with(char::is_uppercase) || (number && end.is_some()) {
                    end = Some(ws[j].0 + word.len());
                } else if number {
                    // `rue du 8 Mai`: a number may come before the capitalized name.
                } else if end.is_some() && !word.starts_with(char::is_uppercase) {
                    // `rue de la Paix est fermée`: lowercase words after the name end it,
                    // unless a capitalized word follows (`rue de la Paix de Nantes` stays short).
                    let next_capitalized = ws
                        .get(j + 1)
                        .is_some_and(|(_, n)| n.starts_with(char::is_uppercase));
                    if !(matches!(word, "de" | "du" | "des" | "la" | "le" | "l")
                        && next_capitalized)
                    {
                        break;
                    }
                }
                j += 1;
            }
            end
        } else {
            // English: 1 to 3 capitalized words, then the type.
            let mut end = None;
            for j in k + 1..ws.len().min(k + 4) {
                let prev_end = ws[j - 1].0 + ws[j - 1].1.len();
                if !adjacent(text, prev_end, ws[j].0)
                    || !ws[j - 1].1.starts_with(char::is_uppercase)
                {
                    break;
                }
                if STREET_TYPES_EN.contains(&dict::fold(ws[j].1).as_str())
                    && ws[j].1.starts_with(char::is_uppercase)
                {
                    end = Some(ws[j].0 + ws[j].1.len());
                    break;
                }
            }
            end
        };
        if let Some(end) = end {
            out.push(span(start, end, PiiKind::Address, PATTERN));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&str, PiiKind)> {
        let mut spans = super::super::merge::merge(find(text));
        spans.sort_by_key(|s| s.start);
        spans.iter().map(|s| (s.text(text), s.kind)).collect()
    }

    #[test]
    fn emails_glued_to_punctuation() {
        assert_eq!(
            found("Écrivez à claire.martin@exemple.fr, ou (jean+test@mail.co.uk)."),
            [
                ("claire.martin@exemple.fr", PiiKind::Email),
                ("jean+test@mail.co.uk", PiiKind::Email)
            ]
        );
        assert!(found("Le prix @ 3 euros, user@localhost").is_empty());
    }

    #[test]
    fn french_and_international_phones() {
        assert_eq!(
            found("Tél. 06 12 34 56 78 ou 01.23.45.67.89 / +33 6 12 34 56 78"),
            [
                ("06 12 34 56 78", PiiKind::Phone),
                ("01.23.45.67.89", PiiKind::Phone),
                ("+33 6 12 34 56 78", PiiKind::Phone)
            ]
        );
        assert_eq!(
            found("Call +44 20 7946 0958 or +33 (0)6 12 34 56 78."),
            [
                ("+44 20 7946 0958", PiiKind::Phone),
                ("+33 (0)6 12 34 56 78", PiiKind::Phone)
            ]
        );
        // Too short, too long, a date, an amount.
        assert!(found("Réf 06 12 34, commande 061234567890, le 12.03.2024, 1 000 €").is_empty());
    }

    #[test]
    fn iban_with_spaces() {
        assert_eq!(
            found("IBAN : FR76 3000 6000 0112 3456 7890 189 merci"),
            [("FR76 3000 6000 0112 3456 7890 189", PiiKind::Iban)]
        );
        assert_eq!(
            found("IBAN FR7630006000011234567890189."),
            [("FR7630006000011234567890189", PiiKind::Iban)]
        );
        // Wrong check digits.
        assert!(found("FR77 3000 6000 0112 3456 7890 189").is_empty());
    }

    #[test]
    fn siren_needs_a_keyword_siret_does_not() {
        assert_eq!(
            found("SIREN 732 829 320, SIRET 73282932000074"),
            [
                ("732 829 320", PiiKind::Siren),
                ("73282932000074", PiiKind::Siret)
            ]
        );
        // A Luhn-valid 9-digit number without context is an order number.
        assert!(found("Commande 732829320 expédiée").is_empty());
        // Invalid SIRET ignored.
        assert!(found("SIRET 73282932000075").is_empty());
    }

    #[test]
    fn vat_bic_and_ip() {
        assert_eq!(
            found("TVA FR44732829320, BIC : AGRIFRPP, depuis 192.168.1.10."),
            [
                ("FR44732829320", PiiKind::Vat),
                ("AGRIFRPP", PiiKind::Bic),
                ("192.168.1.10", PiiKind::Ip)
            ]
        );
        assert_eq!(
            found("ip 2001:db8::1 at 12:30:00"),
            [("2001:db8::1", PiiKind::Ip)]
        );
        assert!(found("BIENVENUE à tous, version 1.2.3").is_empty());
    }

    #[test]
    fn persons_by_civility_or_first_name() {
        assert_eq!(
            found("Bonjour M. Dupont, Mme Claire Martin et Jean-Pierre LEFEBVRE."),
            [
                ("Dupont", PiiKind::Person),
                ("Claire Martin", PiiKind::Person),
                ("Jean-Pierre LEFEBVRE", PiiKind::Person)
            ]
        );
        assert_eq!(
            found("Dear Mr Smith, John Taylor called."),
            [("Smith", PiiKind::Person), ("John Taylor", PiiKind::Person)]
        );
        // A first name alone, or followed by a lowercase word, is not enough.
        assert!(found("Pierre est venu. Le Monde.").is_empty());
    }

    #[test]
    fn addresses_and_postcodes() {
        assert_eq!(
            found("Livraison au 12 rue de la Paix, 75002 Paris."),
            [
                ("12 rue de la Paix", PiiKind::Address),
                ("75002", PiiKind::Postcode),
                ("Paris", PiiKind::Location)
            ]
        );
        assert_eq!(
            found("Ship to 221B Baker Street, London."),
            [("221B Baker Street", PiiKind::Address)]
        );
        assert_eq!(
            found("3 bis, avenue Foch 44000 Nantes"),
            [
                ("3 bis, avenue Foch", PiiKind::Address),
                ("44000", PiiKind::Postcode),
                ("Nantes", PiiKind::Location)
            ]
        );
        assert!(found("J'ai 3 rues à traverser et 12 pommes.").is_empty());
    }

    #[test]
    fn non_ascii_text_keeps_char_boundaries() {
        // Must not panic on multi-byte characters next to the patterns.
        let text = "Éléonore — ☎ 06 12 34 56 78 — 🚀 été@exemple.fr — Ångström";
        let spans = find(text);
        for s in &spans {
            let _ = s.text(text);
        }
        assert!(spans.iter().any(|s| s.kind == PiiKind::Phone));
    }
}
