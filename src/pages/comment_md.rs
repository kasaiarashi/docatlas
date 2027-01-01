//! Converts plain source doc comments into safe markdown.
//! Contract: docs/design/pages.md ("Comment to markdown").
//! Comment text to markdown.

struct ListLevel {
    source_indent: usize,
    content_indent: usize,
}

/// Formats a plain doc comment into markdown where raw markup renders as text,
/// lists stay lists, `` `code` `` stays code, URLs autolink, and indented examples
/// become fenced `text` blocks.
pub fn format(text: &str) -> String {
    let normalized;
    let text = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        normalized.as_str()
    } else {
        text
    };

    let lines: Vec<&str> = text.split('\n').collect();
    let mut output: Vec<String> = Vec::new();
    let mut levels: Vec<ListLevel> = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut first_prefix = String::new();
    let mut previous = "";
    let mut last_was_item = false;

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let body = line.trim();
        let indent = leading_whitespace_chars(line);
        let after_blank = previous.is_empty();
        previous = body;

        if body.is_empty() {
            flush(&mut paragraph, &first_prefix, &mut output);
            i += 1;
            continue;
        }

        if let Some((mark, rest)) = match_list_item(body) {
            if !levels.is_empty() || after_blank || starts_list(&lines, i, indent) {
                while levels.last().is_some_and(|l| l.source_indent > indent) {
                    levels.pop();
                }
                if levels.last().is_some_and(|l| l.source_indent == indent) {
                    levels.pop();
                }

                flush(&mut paragraph, &first_prefix, &mut output);
                if !last_was_item && !output.is_empty() {
                    output.push(String::new());
                }

                let out_indent = levels.last().map_or(0, |l| l.content_indent);
                let first_char = mark.chars().next().unwrap_or('-');
                let is_letter = first_char.is_alphabetic();
                let out_mark = if first_char.is_ascii_digit() {
                    mark
                } else {
                    "-"
                };
                first_prefix = format!("{}{} ", " ".repeat(out_indent), out_mark);
                levels.push(ListLevel {
                    source_indent: indent,
                    content_indent: out_indent + out_mark.len() + 1,
                });
                paragraph.push(if is_letter { body } else { rest });
                last_was_item = true;
                i += 1;
                continue;
            }
        }

        if !levels.is_empty() {
            let first_char = body.chars().next().unwrap_or(' ');
            let leaves = indent <= levels.last().unwrap().source_indent
                && (after_blank || first_char.is_uppercase());
            if !leaves && !after_blank {
                paragraph.push(body);
                i += 1;
                continue;
            }
            while levels.last().is_some_and(|l| indent <= l.source_indent) {
                levels.pop();
            }
            start_block(
                &mut paragraph,
                &mut first_prefix,
                &mut output,
                &mut last_was_item,
                &levels,
            );
            paragraph.push(body);
            i += 1;
            continue;
        }

        if indent >= 2 && i > 0 && (after_blank || lines[i - 1].trim_end().ends_with(':')) {
            let mut last = i;
            for j in (i + 1)..lines.len() {
                let next = lines[j].trim();
                let blank_before = lines[j - 1].trim().is_empty();
                if !next.is_empty()
                    && (leading_whitespace_chars(lines[j]) < 2
                        || (blank_before && match_list_item(next).is_some()))
                {
                    break;
                }
                if !next.is_empty() {
                    last = j;
                }
            }

            let code = &lines[i..=last];
            if !code.iter().any(|l| l.contains("<!--")) {
                let common = code
                    .iter()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| leading_whitespace_chars(l))
                    .min()
                    .unwrap_or(0);
                let ticks = max_backtick_run(code);
                let fence = "`".repeat((ticks + 1).max(3));
                start_block(
                    &mut paragraph,
                    &mut first_prefix,
                    &mut output,
                    &mut last_was_item,
                    &levels,
                );
                output.push(format!("{fence}text"));
                for &cl in code {
                    output.push(drop_leading_chars(cl, common).to_string());
                }
                output.push(fence);
                i = last + 1;
                previous = "";
                continue;
            }
        }

        if paragraph.is_empty() {
            start_block(
                &mut paragraph,
                &mut first_prefix,
                &mut output,
                &mut last_was_item,
                &levels,
            );
        }
        paragraph.push(body);
        i += 1;
    }

    flush(&mut paragraph, &first_prefix, &mut output);
    output.join("\n")
}

fn flush(paragraph: &mut Vec<&str>, first_prefix: &str, output: &mut Vec<String>) {
    if !paragraph.is_empty() {
        let joined = paragraph.join(" ");
        output.push(format!("{first_prefix}{}", escape(&joined)));
        paragraph.clear();
    }
}

fn start_block(
    paragraph: &mut Vec<&str>,
    first_prefix: &mut String,
    output: &mut Vec<String>,
    last_was_item: &mut bool,
    levels: &[ListLevel],
) {
    flush(paragraph, first_prefix, output);
    if !output.is_empty() {
        output.push(String::new());
    }
    *last_was_item = false;
    *first_prefix = " ".repeat(levels.last().map_or(0, |l| l.content_indent));
}

fn leading_whitespace_chars(s: &str) -> usize {
    s.chars().take_while(|c| c.is_whitespace()).count()
}

fn drop_leading_chars(s: &str, count: usize) -> &str {
    match s.char_indices().nth(count) {
        Some((idx, _)) => &s[idx..],
        None => "",
    }
}

fn max_backtick_run(lines: &[&str]) -> usize {
    let mut best = 0usize;
    for &line in lines {
        let mut run = 0usize;
        for b in line.bytes() {
            if b == b'`' {
                run += 1;
                if run > best {
                    best = run;
                }
            } else {
                run = 0;
            }
        }
    }
    best
}

/// Matches `^([-*•]|\d{1,3}[.)]|[a-z]\))\s+(\S.*)$` on a single line.
fn match_list_item(line: &str) -> Option<(&str, &str)> {
    let mut chars = line.char_indices();
    let (_, first) = chars.next()?;
    let mark_end = if matches!(first, '-' | '*' | '\u{2022}') {
        first.len_utf8()
    } else if first.is_ascii_digit() {
        let mut digits = 1usize;
        let mut end = first.len_utf8();
        for (idx, ch) in chars.by_ref() {
            if ch.is_ascii_digit() && digits < 3 {
                digits += 1;
                end = idx + ch.len_utf8();
            } else if matches!(ch, '.' | ')') {
                end = idx + ch.len_utf8();
                break;
            } else {
                return None;
            }
        }
        if !line[..end].ends_with(['.', ')']) {
            return None;
        }
        end
    } else if first.is_ascii_lowercase() {
        let (idx, second) = chars.next()?;
        if second != ')' {
            return None;
        }
        idx + 1
    } else {
        return None;
    };

    let after_mark = &line[mark_end..];
    let mut ws_end = 0usize;
    for (idx, ch) in after_mark.char_indices() {
        if ch.is_whitespace() {
            ws_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if ws_end == 0 {
        return None;
    }
    let rest = &after_mark[ws_end..];
    if rest.is_empty() {
        return None;
    }
    Some((&line[..mark_end], rest))
}

/// A line inside a paragraph that starts with a list mark can also be wrapped text.
fn starts_list(lines: &[&str], index: usize, indent: usize) -> bool {
    if index == 0
        || indent > 0
        || lines[index - 1]
            .trim_end()
            .chars()
            .last()
            .is_some_and(|c| matches!(c, ':' | '.' | ';' | ')'))
    {
        return true;
    }
    lines[index + 1..]
        .iter()
        .take_while(|l| !l.trim().is_empty())
        .any(|l| match_list_item(l).is_some())
}

enum Token {
    Code(usize, usize),
    Url(usize, usize),
}

fn find_next_token(text: &str, from: usize) -> Option<Token> {
    let bytes = text.as_bytes();
    let mut pos = from;
    while pos < bytes.len() {
        // Inline code span: (?<!`)(?<ticks>`+)(?!`)(?<code>(?:(?!<!--).)+?)(?<!`)\k<ticks>(?!`)
        if bytes[pos] == b'`' && (pos == 0 || bytes[pos - 1] != b'`') {
            let mut k = 1usize;
            while pos + k < bytes.len() && bytes[pos + k] == b'`' {
                k += 1;
            }
            let content_start = pos + k;
            if let Some(close_end) = find_closing_ticks(text, content_start, k) {
                return Some(Token::Code(pos, close_end));
            }
            pos = content_start;
            continue;
        }

        // URL: https?://[^\s<>()\[\]`"']*[^\s<>()\[\]`"'.,;:!?]
        if let Some(scheme_len) = match_url_scheme(&text[pos..]) {
            if let Some(url_end) = scan_url_end(text, pos, scheme_len) {
                return Some(Token::Url(pos, url_end));
            }
        }

        // Advance by one UTF-8 char.
        let ch_len = text[pos..].chars().next().map_or(1, char::len_utf8);
        pos += ch_len;
    }
    None
}

fn find_closing_ticks(text: &str, content_start: usize, k: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut scan = content_start;
    while scan < bytes.len() {
        if bytes[scan] == b'`' {
            let mut run = 1usize;
            while scan + run < bytes.len() && bytes[scan + run] == b'`' {
                run += 1;
            }
            if run == k && scan > content_start {
                if !text[content_start..scan].contains("<!--") {
                    return Some(scan + run);
                }
                return None;
            }
            scan += run;
            continue;
        }
        if bytes[scan] == b'<' && text[scan..].starts_with("<!--") {
            return None;
        }
        scan += 1;
    }
    None
}

fn match_url_scheme(s: &str) -> Option<usize> {
    if s.starts_with("https://") {
        Some(8)
    } else if s.starts_with("http://") {
        Some(7)
    } else {
        None
    }
}

fn scan_url_end(text: &str, start: usize, scheme_len: usize) -> Option<usize> {
    let body = &text[start + scheme_len..];
    let mut end = start + scheme_len;
    for (idx, ch) in body.char_indices() {
        if ch.is_whitespace() || matches!(ch, '<' | '>' | '(' | ')' | '[' | ']' | '`' | '"' | '\'')
        {
            break;
        }
        end = start + scheme_len + idx + ch.len_utf8();
    }
    while end > start + scheme_len {
        let last = text[start + scheme_len..end].chars().next_back()?;
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    if end > start + scheme_len {
        Some(end)
    } else {
        None
    }
}

fn escape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut position = 0usize;

    while let Some(tok) = find_next_token(text, position) {
        match tok {
            Token::Code(start, end) => {
                escape_text(text, position, start, &mut result);
                result.push_str(&text[start..end]);
                position = end;
            }
            Token::Url(start, end) => {
                escape_text(text, position, start, &mut result);
                result.push('<');
                result.push_str(&text[start..end]);
                result.push('>');
                position = end;
            }
        }
    }
    escape_text(text, position, text.len(), &mut result);

    escape_line_start(result)
}

fn escape_text(text: &str, from: usize, to: usize, result: &mut String) {
    for (offset, c) in text[from..to].char_indices() {
        let i = from + offset;
        let before = text[..i].chars().next_back().unwrap_or(' ');
        let after = text[i + c.len_utf8()..].chars().next().unwrap_or(' ');
        let should_escape = match c {
            '<' | '[' | '`' | '~' | '|' => true,
            '\\' => is_punctuation_or_symbol(after),
            '*' => !(before.is_whitespace() && after.is_whitespace()),
            '_' => !(before.is_alphanumeric() && after.is_alphanumeric()),
            '&' => starts_entity(&text[i..]),
            _ => false,
        };
        if should_escape {
            result.push('\\');
        }
        result.push(c);
    }
}

fn is_punctuation_or_symbol(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_punctuation()
    } else {
        !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
    }
}

/// Matches `^&(#|\w+;)`.
fn starts_entity(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('&') else {
        return false;
    };
    if rest.starts_with('#') {
        return true;
    }
    let mut word_len = 0usize;
    for ch in rest.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            word_len += 1;
        } else {
            return word_len > 0 && ch == ';';
        }
    }
    false
}

/// Escapes markdown block-start markers at the beginning of a paragraph:
/// `^(#|>|[-+=](?=\s|$|=|-))` -> `\$1`, and `^(\d+)([.)])(?=\s|$)` -> `$1\$2`.
fn escape_line_start(escaped: String) -> String {
    let mut chars = escaped.chars();
    let Some(first) = chars.next() else {
        return escaped;
    };

    if matches!(first, '#' | '>') {
        return format!("\\{escaped}");
    }

    if matches!(first, '-' | '+' | '=') {
        let next = chars.next();
        if next.is_none() || next.is_some_and(|c| c.is_whitespace() || matches!(c, '=' | '-')) {
            return format!("\\{escaped}");
        }
        return escaped;
    }

    if first.is_ascii_digit() {
        for (idx, ch) in escaped.char_indices() {
            if ch.is_ascii_digit() {
                continue;
            }
            if matches!(ch, '.' | ')') {
                let after = escaped[idx + 1..].chars().next();
                if after.is_none() || after.is_some_and(char::is_whitespace) {
                    let mut out = String::with_capacity(escaped.len() + 1);
                    out.push_str(&escaped[..idx]);
                    out.push('\\');
                    out.push_str(&escaped[idx..]);
                    return out;
                }
            }
            break;
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_paragraphs_and_splits_on_blank_lines() {
        assert_eq!(
            format("First line\nsecond line.\n\nNew paragraph."),
            "First line second line.\n\nNew paragraph."
        );
    }

    #[test]
    fn formats_result_fixture_comment() {
        let input = "Holds a value or an error. Use Result<void> for a call without a value:\n - test it with `IsOk`\n - then read `Value`";
        let expected = "Holds a value or an error. Use Result\\<void> for a call without a value:\n\n- test it with `IsOk`\n- then read `Value`";
        assert_eq!(format(input), expected);
    }

    #[test]
    fn nested_numbered_and_lettered_lists() {
        let input = "Steps:\n1. First item\n   a) sub one\n   b) sub two\n2. Second item\n   continued line\nAfter list.";
        let expected = "Steps:\n\n1. First item\n   - a) sub one\n   - b) sub two\n2. Second item continued line\n\nAfter list.";
        assert_eq!(format(input), expected);
    }

    #[test]
    fn indented_code_block_with_dynamic_fence() {
        let input = "Example:\n  auto x = ```;\n  return x;";
        let expected = "Example:\n\n````text\nauto x = ```;\nreturn x;\n````";
        assert_eq!(format(input), expected);
    }

    #[test]
    fn preserves_inline_code_and_autolinks_urls() {
        let input = "See `a < b && c_d` at https://example.com/a_b/c. Also x_y and _z_.";
        let expected = "See `a < b && c_d` at <https://example.com/a_b/c>. Also x_y and \\_z\\_.";
        assert_eq!(format(input), expected);
    }

    #[test]
    fn escapes_markdown_characters_and_block_starts() {
        assert_eq!(format("a * b and *em*"), "a * b and \\*em\\*");
        assert_eq!(format("# heading"), "\\# heading");
        assert_eq!(format("> quote"), "\\> quote");
        assert_eq!(format("a & b &amp; &#10;"), "a & b \\&amp; \\&#10;");
        assert_eq!(
            format("[link] ~tilde~ |pipe|"),
            "\\[link] \\~tilde\\~ \\|pipe\\|"
        );
    }

    #[test]
    fn wrapped_dash_in_paragraph_is_not_a_list() {
        let input = "This value represents\n- one unit of distance";
        assert_eq!(
            format(input),
            "This value represents - one unit of distance"
        );
    }

    #[test]
    fn multi_digit_line_start_and_html_comment_guards() {
        assert_eq!(format("1000. big number"), "1000\\. big number");
        assert_eq!(format("1000) big paren"), "1000\\) big paren");
        assert_eq!(format("---"), "\\---");
        assert_eq!(format("==="), "\\===");
        assert_eq!(format("a\\b and \\*"), "a\\b and \\\\\\*");
        // Inline code containing `<!--` must NOT stay an unescaped code span.
        assert_eq!(format("`<!--`"), "\\`\\<!--\\`");
        // Indented block containing `<!--` must NOT become a fenced block.
        let indented = "Example:\n  <!-- comment -->\n  x = 1;";
        assert!(!format(indented).contains("```text"));
    }
}
