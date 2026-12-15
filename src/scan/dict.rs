//! Embedded dictionaries (first names, last names, cities; French + English)
//! for content detection. Distinct from the preset generation lists
//! (`src/presets/data`): detection must not only recognize sosie's own fakes.
//!
//! `data/*.txt` are built from open data by `tools/dicts/build_dicts.py`
//! (INSEE, US Census). The column model was trained on the smaller lists of
//! `data/model/`: its features read [`model`], never the large lists, so that
//! enriching the dictionaries does not shift what the model sees.

use std::collections::HashSet;
use std::sync::OnceLock;

/// Lowercase, accents folded: `Hélène` -> `helene`, `Besançon` -> `besancon`.
pub fn fold(s: &str) -> String {
    s.trim()
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' | 'õ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ÿ' => 'y',
            'ñ' => 'n',
            _ => c,
        })
        .collect()
}

fn load(source: &str) -> HashSet<String> {
    source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(fold)
        .collect()
}

fn first_names() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| load(include_str!("data/first_names.txt")))
}

fn last_names() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| load(include_str!("data/last_names.txt")))
}

fn cities() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| load(include_str!("data/cities.txt")))
}

/// The dictionaries the column model was trained with (frozen).
pub(crate) mod model {
    use super::{HashSet, OnceLock, fold, load};

    fn first_names() -> &'static HashSet<String> {
        static SET: OnceLock<HashSet<String>> = OnceLock::new();
        SET.get_or_init(|| load(include_str!("data/model/first_names.txt")))
    }

    fn last_names() -> &'static HashSet<String> {
        static SET: OnceLock<HashSet<String>> = OnceLock::new();
        SET.get_or_init(|| load(include_str!("data/model/last_names.txt")))
    }

    fn cities() -> &'static HashSet<String> {
        static SET: OnceLock<HashSet<String>> = OnceLock::new();
        SET.get_or_init(|| load(include_str!("data/model/cities.txt")))
    }

    pub(crate) fn is_first_name(value: &str) -> bool {
        let v = fold(value);
        first_names().contains(&v)
            || v.split_once('-')
                .is_some_and(|(head, _)| first_names().contains(head))
    }

    pub(crate) fn is_last_name(value: &str) -> bool {
        last_names().contains(&fold(value))
    }

    pub(crate) fn is_city(value: &str) -> bool {
        let v = fold(value);
        let v = v.split(" cedex").next().unwrap_or(&v).trim();
        cities().contains(v)
    }
}

/// A whole value that is a known first name. A compound first name counts by
/// its first part (`Jean-Pierre`).
pub fn is_first_name(value: &str) -> bool {
    let v = fold(value);
    first_names().contains(&v)
        || v.split_once('-')
            .is_some_and(|(head, _)| first_names().contains(head))
}

/// A whole value that is a known last name.
pub fn is_last_name(value: &str) -> bool {
    last_names().contains(&fold(value))
}

/// A whole value that is a known city (a trailing `cedex` is ignored).
pub fn is_city(value: &str) -> bool {
    let v = fold(value);
    let v = v.split(" cedex").next().unwrap_or(&v).trim();
    cities().contains(v)
}

/// 2 to 4 words, one a known first name and another a known last name, in any
/// order (`Claire Martin`, `MARTIN Claire`).
pub fn is_full_name(value: &str) -> bool {
    let words: Vec<String> = fold(value)
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| c == ',' || c == '.').to_string())
        .collect();
    if !(2..=4).contains(&words.len()) {
        return false;
    }
    words.iter().enumerate().any(|(i, first)| {
        is_first_name(first)
            && words
                .iter()
                .enumerate()
                .any(|(j, last)| j != i && last_names().contains(last))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionaries_fold_case_and_accents() {
        assert!(is_first_name("Hélène"));
        assert!(is_first_name("Jean-Pierre"));
        assert!(is_last_name("LEFEBVRE"));
        assert!(is_city("Besançon"));
        assert!(is_city("PARIS CEDEX 08"));
        assert!(!is_city("Table basse"));
    }

    #[test]
    fn full_names_need_a_first_and_a_last_name() {
        assert!(is_full_name("Claire Martin"));
        assert!(is_full_name("MARTIN Claire"));
        assert!(is_full_name("John Smith"));
        assert!(!is_full_name("Claire"));
        assert!(!is_full_name("Table basse en chêne"));
    }
}
