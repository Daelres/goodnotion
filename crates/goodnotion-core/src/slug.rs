/// Converts an engine identifier into a safe directory name.
///
/// Only ASCII alphanumerics, `-`, and `_` are kept; all other characters are
/// replaced with `-`, consecutive `-` are collapsed, and leading/trailing `-`
/// are trimmed. Never returns `.`, `..`, or an empty string.
pub fn engine_slug(engine_id: &str) -> String {
    let mut out = String::with_capacity(engine_id.len());
    let mut prev_dash = false;

    for ch in engine_id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }

    if out.is_empty() || out == "." || out == ".." {
        "engine".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::engine_slug;

    #[test]
    fn slug_sanitizes_colons_slashes_and_traversal() {
        assert_eq!(engine_slug("vision"), "vision");
        assert_eq!(engine_slug("ollama:qwen3-vl:8b"), "ollama-qwen3-vl-8b");
        assert_eq!(engine_slug("ollama:deepseek-ocr"), "ollama-deepseek-ocr");
        assert_eq!(engine_slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(engine_slug(".."), "engine");
        assert_eq!(engine_slug("///"), "engine");
        assert_eq!(engine_slug(""), "engine");
    }
}
