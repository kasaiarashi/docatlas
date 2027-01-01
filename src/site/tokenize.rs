//! Search tokenization and English stemming. Contract: docs/design/site.md (Search index).

/// Split at non-alphanumeric, lower case, camel-case parts, drop one-character tokens.
pub fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            current.push(c);
        } else if !current.is_empty() {
            push_word(&mut out, &current);
            current.clear();
        }
    }
    if !current.is_empty() {
        push_word(&mut out, &current);
    }
    out
}

fn push_word(out: &mut Vec<String>, word: &str) {
    for t in word_tokens(word) {
        let t = stem(&t);
        if t.len() >= 2 {
            out.push(t);
        }
    }
}

fn word_tokens(word: &str) -> Vec<String> {
    let lower = word.to_lowercase();
    let mut parts = Vec::new();
    let mut start = 0;
    let chars: Vec<char> = word.chars().collect();
    if chars.is_empty() {
        return parts;
    }
    for i in 1..chars.len() {
        let prev = chars[i - 1];
        let cur = chars[i];
        let boundary = cur.is_uppercase() && (prev.is_lowercase() || prev.is_numeric())
            || cur.is_numeric() != prev.is_numeric();
        if boundary {
            let slice: String = chars[start..i].iter().collect();
            if slice.len() > 1 {
                parts.push(slice.to_lowercase());
            }
            start = i;
        }
    }
    let tail: String = chars[start..].iter().collect();
    if tail.len() > 1 {
        parts.push(tail.to_lowercase());
    }
    if lower.len() > 1 {
        parts.push(lower);
    }
    parts.sort();
    parts.dedup();
    parts
}

/// English plural trimming for words of four letters or more.
pub fn stem(word: &str) -> String {
    if word.chars().count() < 4 {
        return word.to_string();
    }
    if let Some(stem) = word.strip_suffix("ies") {
        // As in assets/search.js: "flies" gives "fly", "ties" stays.
        if stem.len() >= 2 {
            return format!("{stem}y");
        }
    }
    if let Some(stem) = word.strip_suffix("es") {
        if stem.len() >= 3 {
            if stem.ends_with(['s', 'x', 'z']) || stem.ends_with("ch") || stem.ends_with("sh") {
                return stem.to_string();
            }
            if !stem.ends_with('s') {
                return stem.to_string();
            }
        }
    }
    if word.ends_with('s') && !word.ends_with("ss") && !word.ends_with("us") {
        return word[..word.len() - 1].to_string();
    }
    word.to_string()
}

/// The first two characters of a token, or `_` + hex code point for other scripts.
/// Must equal `shardKey` in assets/search.js.
pub fn shard_key(token: &str) -> String {
    let mut chars = token.chars();
    let plain = |c: &char| c.is_ascii_lowercase() || c.is_ascii_digit();
    match (chars.next(), chars.next().filter(plain)) {
        (Some(a), Some(b)) if plain(&a) => format!("{a}{b}"),
        (Some(a), None) if plain(&a) => a.to_string(),
        (Some(a), _) => format!("_{:x}", a as u32),
        (None, _) => "_".to_string(),
    }
}

/// The marks of generated pages and empty parameter rows say nothing to a reader.
fn is_noise(line: &str) -> bool {
    if line.starts_with("<!--") && line.ends_with("-->") {
        return true;
    }
    let Some(row) = line.strip_prefix('|') else {
        return false;
    };
    let cells: Vec<&str> = row
        .trim_end_matches('|')
        .split('|')
        .map(str::trim)
        .collect();
    let is_rule = cells
        .iter()
        .all(|c| !c.is_empty() && c.chars().all(|x| matches!(x, '-' | ':')));
    is_rule || cells == ["Parameter", "Description"] || (cells.len() == 2 && cells[1].is_empty())
}

pub fn plain_text(lines: &[String]) -> String {
    let mut out = String::new();
    let text = crate::site::redact::clear(&lines.join("\n"));
    let text = crate::site::markdown::readable(&text);
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || is_noise(t) {
            continue;
        }
        if t.starts_with('#') {
            let rest = t.trim_start_matches('#').trim();
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&rest.replace(crate::site::redact::MARK, ""));
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            continue;
        }
        let mut s = t.replace(crate::site::redact::MARK, "");
        for pref in ["**", "__", "*", "_", "`"] {
            s = s.replace(pref, "");
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(s.trim());
        if out.len() > 800 {
            break;
        }
    }
    if let Some((end, _)) = out.char_indices().nth(600) {
        out.truncate(end);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[test]
    fn stem_table_matches_fixture() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stem.txt");
        let text = fs::read_to_string(&path).unwrap();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (word, want) = line.split_once('\t').unwrap_or_else(|| {
                panic!("stem.txt lines must be word<TAB>stem: {line}");
            });
            assert_eq!(stem(word), want, "stem({word})");
        }
    }

    #[test]
    fn camel_and_shard() {
        let t = tokenize("ClientOptions");
        assert!(t.contains(&"client".to_string()));
        assert!(t.contains(&"option".to_string()));
        assert_eq!(shard_key("connect"), "co");
        assert_eq!(shard_key("v2"), "v2");
        assert_eq!(shard_key("a"), "a");
        assert_eq!(shard_key("été"), "_e9");
    }

    #[test]
    fn plain_text_cuts_between_characters_and_skips_marks() {
        let lines = vec![
            "<!-- BEGIN HUMAN: x -->".to_string(),
            "| Parameter | Description |".into(),
            "| --- | --- |".into(),
            "| `a` | |".into(),
            "| `b` | the count |".into(),
            "é".repeat(700),
        ];
        let text = plain_text(&lines);
        assert!(text.starts_with("| b | the count | é"), "{text}");
        assert_eq!(text.chars().count(), 600);
    }
}
