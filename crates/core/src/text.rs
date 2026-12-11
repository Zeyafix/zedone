use icu_casemap::CaseMapper;
use icu_normalizer::{ComposingNormalizer, DecomposingNormalizer};

pub fn comparison_key(value: &str) -> String {
    let decomposed = DecomposingNormalizer::new_nfd().normalize(value);
    let folded = CaseMapper::new().fold_string(&decomposed);
    ComposingNormalizer::new_nfc()
        .normalize(&folded)
        .into_owned()
}

fn contains_ascii_folded(haystack: &[u8], folded_needle: &[u8]) -> bool {
    let Some((&first, rest)) = folded_needle.split_first() else {
        return true;
    };
    if folded_needle.len() > haystack.len() {
        return false;
    }
    let last_start = haystack.len() - folded_needle.len();
    for i in 0..=last_start {
        if haystack[i].to_ascii_lowercase() == first
            && haystack[i + 1..i + folded_needle.len()]
                .iter()
                .zip(rest)
                .all(|(&a, &b)| a.to_ascii_lowercase() == b)
        {
            return true;
        }
    }
    false
}

fn fast_fold_simple_char(ch: char) -> Option<char> {
    if ch.is_ascii() {
        return Some(ch.to_ascii_lowercase());
    }
    match ch {
        'А'..='Я' => char::from_u32(ch as u32 + 0x20),
        'а'..='я' | 'ё' | '·' => Some(ch),
        'Ё' => Some('ё'),
        _ => None,
    }
}

fn try_simple_line_contains(line: &str, needle: &str) -> Option<bool> {
    let mut needle_chars = needle.chars();
    let first_needle = needle_chars.next()?;
    let rest_needle = needle_chars.as_str();
    let mut iter = line.chars();
    while let Some(ch) = iter.next() {
        let folded = fast_fold_simple_char(ch)?;
        if folded == first_needle {
            let mut look = iter.clone();
            let mut matched = true;
            for want in rest_needle.chars() {
                let Some(next_ch) = look.next() else {
                    matched = false;
                    break;
                };
                let next_folded = fast_fold_simple_char(next_ch)?;
                if next_folded != want {
                    matched = false;
                    break;
                }
            }
            if matched {
                if let Some(after) = look.next() {
                    fast_fold_simple_char(after)?;
                }
                return Some(true);
            }
        }
    }
    Some(false)
}

pub fn contains_comparison_key(haystack: &str, normalized_needle: &str) -> bool {
    if normalized_needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() {
        return normalized_needle.is_ascii()
            && contains_ascii_folded(haystack.as_bytes(), normalized_needle.as_bytes());
    }
    if normalized_needle.contains('\n') {
        return comparison_key(haystack).contains(normalized_needle);
    }
    let needle_ascii = normalized_needle.is_ascii();
    let needle_simple = normalized_needle
        .chars()
        .all(|c| fast_fold_simple_char(c) == Some(c));
    let mut nfd = None;
    let mut mapper = None;
    let mut nfc = None;
    let mut decomposed = String::new();
    let mut normalized = String::new();
    for line in haystack.split('\n') {
        if line.is_empty() {
            continue;
        }
        if line.is_ascii() {
            if needle_ascii && contains_ascii_folded(line.as_bytes(), normalized_needle.as_bytes())
            {
                return true;
            }
            continue;
        }
        if needle_simple && let Some(found) = try_simple_line_contains(line, normalized_needle) {
            if found {
                return true;
            }
            continue;
        }
        let nfd = nfd.get_or_insert_with(DecomposingNormalizer::new_nfd);
        let mapper = mapper.get_or_insert_with(CaseMapper::new);
        let nfc = nfc.get_or_insert_with(ComposingNormalizer::new_nfc);
        decomposed.clear();
        let _ = nfd.normalize_to(line, &mut decomposed);
        let folded = mapper.fold_string(&decomposed);
        normalized.clear();
        let _ = nfc.normalize_to(&folded, &mut normalized);
        if normalized.contains(normalized_needle) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{comparison_key as key, contains_comparison_key};

    #[test]
    fn canonical_folding_preserves_literal_distinctions_and_source_whitespace() {
        for (a, b) in [
            ("Café", "Cafe\u{301}"),
            ("Straße", "STRASSE"),
            ("Й", "и\u{306}"),
            ("Ё", "Е\u{308}"),
            ("ᾃ", "ἃι"),
        ] {
            assert_eq!(key(a), key(b));
        }
        for (a, b) in [
            ("е", "ё"),
            ("Е", "Ё"),
            ("Ａ", "A"),
            ("e", "é"),
            (" a ", "a"),
            ("a  b", "a b"),
            ("a\tb", "a b"),
            ("a\nb", "a b"),
            ("\u{200b}", ""),
            ("план*", "план"),
            ("I", "ı"),
        ] {
            assert_ne!(key(a), key(b));
        }
    }

    #[test]
    fn fast_contains_matches_full_comparison_key_across_unicode_and_multiline_cases() {
        let haystacks = [
            "",
            "Plain ASCII Title 123",
            "Line 1\nCafé Straße Ёлка\nLine 3",
            "ascii line\nſpecial Kelvin\nᾃ й",
            "a\nb\nc",
            "prefix\u{301}\nsuffix",
        ];
        let queries = [
            "",
            "ascii",
            "TITLE 123",
            "cafe\u{301}",
            "STRASSE",
            "ёлка",
            "елка",
            "special",
            "kelvin",
            "ἃι",
            "и\u{306}",
            "1\ncafé",
            "b\nc",
            "missing",
            "é",
        ];
        for haystack in haystacks {
            let full = key(haystack);
            for query in queries {
                let needle = key(query);
                assert_eq!(
                    contains_comparison_key(haystack, &needle),
                    full.contains(&needle),
                    "haystack={haystack:?} query={query:?}"
                );
            }
        }
    }

    #[test]
    fn fast_simple_char_matches_full_comparison_key_and_combining_boundaries() {
        for code in 0u32..=0x0500 {
            let Some(ch) = char::from_u32(code) else {
                continue;
            };
            if let Some(folded) = super::fast_fold_simple_char(ch) {
                assert_eq!(key(&ch.to_string()), folded.to_string(), "char={ch:?}");
            }
        }
        for (haystack, query) in [
            ("Cafe\u{0301}", "cafe"),
            ("И\u{0306} текст", "и"),
            ("Е\u{0308}лка", "е"),
            ("Карточка\u{0301} 00001", "карточка"),
            ("Карточка 00001 P09 k5 · 10", "КАРТОЧКА 00001 p09 K5 · 10"),
            ("Йошкар-Ола Ёжик", "йошкар-ола ёжик"),
            ("Йошкар-Ола Ёжик", "ежик"),
        ] {
            let needle = key(query);
            assert_eq!(
                contains_comparison_key(haystack, &needle),
                key(haystack).contains(&needle),
                "haystack={haystack:?} query={query:?}"
            );
        }
    }
}
