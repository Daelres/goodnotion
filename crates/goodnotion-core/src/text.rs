use unicode_normalization::UnicodeNormalization;

/// Normalizes text for OCR comparison: applies Unicode NFC normalization
/// and collapses all whitespace runs into single ASCII spaces, trimming ends.
pub fn normalize_text(input: &str) -> String {
    let nfc: String = input.nfc().collect();
    nfc.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Computes Character Error Rate (CER) between `reference` and `hypothesis`
/// after [`normalize_text`].
///
/// If both normalized strings are empty, returns `0.0`.
/// If `reference` is empty and `hypothesis` is non-empty, returns the
/// hypothesis character count as `f64` (`edit_distance / ref_len.max(1)`).
pub fn cer(reference: &str, hypothesis: &str) -> f64 {
    let ref_norm = normalize_text(reference);
    let hyp_norm = normalize_text(hypothesis);

    let ref_chars: Vec<char> = ref_norm.chars().collect();
    let hyp_chars: Vec<char> = hyp_norm.chars().collect();

    if ref_chars.is_empty() {
        return if hyp_chars.is_empty() {
            0.0
        } else {
            hyp_chars.len() as f64
        };
    }

    let dist = levenshtein(&ref_chars, &hyp_chars);
    dist as f64 / ref_chars.len() as f64
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.len() < b.len() {
        return levenshtein(b, a);
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];

    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let del = prev[j + 1] + 1;
            let ins = curr[j] + 1;
            let sub = prev[j] + cost;
            curr[j + 1] = del.min(ins).min(sub);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::{cer, normalize_text};

    #[test]
    fn identical_text_has_zero_cer() {
        assert_eq!(cer("Hola mundo", "Hola mundo"), 0.0);
    }

    #[test]
    fn empty_texts_have_zero_cer() {
        assert_eq!(cer("", ""), 0.0);
        assert_eq!(cer("   \n\t ", ""), 0.0);
    }

    #[test]
    fn empty_reference_with_insertions_returns_length() {
        assert_eq!(cer("", "abc"), 3.0);
    }

    #[test]
    fn insertions_increase_cer() {
        // "abc" -> "abxydc": 3 insertions over 3 ref chars = 1.0
        assert!((cer("abc", "abxydc") - 1.0).abs() < 1e-9);
        // "abcd" -> "abcde": 1 insertion over 4 ref chars = 0.25
        assert!((cer("abcd", "abcde") - 0.25).abs() < 1e-9);
    }

    #[test]
    fn accents_nfc_equivalence() {
        let composed = "canción pingüino";
        let decomposed = "cancio\u{0301}n pingu\u{0308}ino";
        assert_eq!(normalize_text(composed), normalize_text(decomposed));
        assert_eq!(cer(composed, decomposed), 0.0);
    }

    #[test]
    fn whitespace_is_collapsed() {
        assert_eq!(
            cer("line one\n  line\t\ttwo  ", "  line   one line two\n"),
            0.0
        );
    }
}
