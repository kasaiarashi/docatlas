//! Finds and cleans C++ doc comments attached to declarations.
//! Rules: docs/design/symbol-index.md ("Comment of a declaration").

use std::collections::HashMap;
use tree_sitter::{Node, Query, QueryCursor, StreamingIterator};

use crate::extract::text::strip_starred_line;

const TAB_WIDTH: usize = 4;
const CONTINUATION_COLUMNS: usize = 4;

#[derive(Clone, Copy)]
struct CommentSpan {
    start: usize,
    end: usize,
    start_line: usize,
    end_line: usize,
    own_line: bool,
    is_line_comment: bool,
}

pub struct DocComments<'a> {
    text: &'a str,
    sanitized: &'a str,
    comment_skip: &'a [String],
    line_starts: Vec<usize>,
    by_end_line: HashMap<usize, CommentSpan>,
    by_start_line: HashMap<usize, CommentSpan>,
}

impl<'a> DocComments<'a> {
    pub fn new(
        text: &'a str,
        sanitized: &'a str,
        root: Node<'_>,
        comment_query: &Query,
        comment_skip: &'a [String],
    ) -> Self {
        let mut line_starts = vec![0usize];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }

        let mut comments = Self {
            text,
            sanitized,
            comment_skip,
            line_starts,
            by_end_line: HashMap::new(),
            by_start_line: HashMap::new(),
        };
        comments.collect(root, comment_query);
        comments
    }

    /// 0-based line index of byte offset `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(idx) => idx,
            Err(ins) => ins.saturating_sub(1),
        }
    }

    /// 1-based line number for `SourceLocation::line`.
    pub fn line_number(&self, offset: usize) -> u32 {
        (self.line_of(offset) + 1) as u32
    }

    /// Returns the cleaned comment directly above the declaration and/or behind it on its last line.
    pub fn find(&self, start: usize, end: usize, allow_trailing: bool) -> String {
        let line = self.line_of(start);
        if !is_blank(self.sanitized, self.line_starts[line], start) {
            return String::new();
        }

        let col = self.column(start);
        let leading = self.clean(&self.leading(line, col));
        let trailing = if allow_trailing {
            self.clean(&self.trailing(end, col))
        } else {
            String::new()
        };

        match (leading.is_empty(), trailing.is_empty()) {
            (true, true) => String::new(),
            (false, true) => leading,
            (true, false) => trailing,
            (false, false) => format!("{leading}\n\n{trailing}"),
        }
    }

    fn collect(&mut self, root: Node<'_>, query: &Query) {
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, root, self.sanitized.as_bytes());
        while let Some(m) = matches.next() {
            for cap in m.captures() {
                let node = cap.node;
                let start = node.start_byte();
                let end = node.end_byte();
                if start >= self.text.len() || end > self.text.len() || start >= end {
                    continue;
                }
                let start_line = self.line_of(start);
                let end_line = self.line_of(end.saturating_sub(1).max(start));
                let span = CommentSpan {
                    start,
                    end,
                    start_line,
                    end_line,
                    own_line: is_blank(self.text, self.line_starts[start_line], start),
                    is_line_comment: self.text[start..].starts_with("//"),
                };
                self.by_end_line.insert(end_line, span);
                self.by_start_line.insert(start_line, span);
            }
        }
    }

    fn leading(&self, declaration_line: usize, declaration_column: usize) -> Vec<CommentSpan> {
        let mut found = Vec::new();
        if declaration_line == 0 {
            return found;
        }
        let mut line: isize = declaration_line as isize - 1;
        while line >= 0 {
            let l = line as usize;
            let raw_line = self.line_text(self.text, l);
            let san_line = self.line_text(self.sanitized, l);
            if raw_line.trim().is_empty() {
                break;
            }
            if san_line.trim().is_empty() || is_prefix_line(san_line) {
                line -= 1;
            } else {
                break;
            }
        }

        while line >= 0 {
            let l = line as usize;
            let Some(&comment) = self.by_end_line.get(&l) else {
                break;
            };
            if !comment.own_line || !is_blank(self.text, comment.end, self.line_end(l)) {
                break;
            }
            if !comment.is_line_comment && !found.is_empty() {
                break;
            }
            found.insert(0, comment);
            line = comment.start_line as isize - 1;
            if !comment.is_line_comment {
                break;
            }
        }

        // The trailing comment of the declaration above can continue on the next lines.
        if line >= 0 {
            if let Some(&above) = self.by_end_line.get(&(line as usize)) {
                if !above.own_line {
                    while !found.is_empty()
                        && self.column(found[0].start) >= declaration_column + CONTINUATION_COLUMNS
                    {
                        found.remove(0);
                    }
                }
            }
        }
        found
    }

    fn trailing(&self, end: usize, declaration_column: usize) -> Vec<CommentSpan> {
        let mut found = Vec::new();
        let mut line = self.line_of(end.saturating_sub(1));
        let Some(&comment) = self.by_start_line.get(&line) else {
            return found;
        };
        if comment.start < end {
            return found;
        }
        let between = self.text[end..comment.start].trim();
        if !matches!(between, "" | ";" | ",") {
            return found;
        }
        if !is_blank(self.text, comment.end, self.line_end(comment.end_line)) {
            return found;
        }

        found.push(comment);
        if comment.is_line_comment {
            loop {
                line += 1;
                let Some(&next) = self.by_start_line.get(&line) else {
                    break;
                };
                if next.own_line
                    && next.is_line_comment
                    && self.column(next.start) >= declaration_column + CONTINUATION_COLUMNS
                {
                    found.push(next);
                } else {
                    break;
                }
            }
        }
        found
    }

    fn clean(&self, comments: &[CommentSpan]) -> String {
        if comments.is_empty() {
            return String::new();
        }
        let mut lines: Vec<String> = Vec::new();
        let spaces = " ".repeat(TAB_WIDTH);

        for &comment in comments {
            let raw = self.text[comment.start..comment.end]
                .trim_end()
                .replace('\r', "")
                .replace('\t', &spaces);
            if comment.is_line_comment {
                let after_slashes = &raw[2..];
                if is_separator_line(after_slashes) {
                    lines.push(String::new());
                } else {
                    let stripped = strip_line_comment_prefix(&raw);
                    let stripped = strip_box_right_edge(stripped);
                    lines.push(stripped.to_string());
                }
                continue;
            }

            let inner = strip_block_comment_delims(&raw);
            let block: Vec<&str> = inner.split('\n').collect();
            let starred = block
                .iter()
                .skip(1)
                .all(|l| l.trim().is_empty() || l.trim_start().starts_with('*'));
            lines.push(block[0].trim_start().to_string());
            let first_rest = lines.len();
            for &l in block.iter().skip(1) {
                if starred {
                    lines.push(strip_starred_line(l).to_string());
                } else {
                    lines.push(l.to_string());
                }
            }
            if !starred {
                let block_indent = block
                    .iter()
                    .skip(1)
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| leading_spaces(l))
                    .min()
                    .unwrap_or(0);
                for line in &mut lines[first_rest..] {
                    if line.len() > block_indent {
                        *line = line[block_indent..].to_string();
                    } else {
                        line.clear();
                    }
                }
            }
        }

        let lines: Vec<String> = lines
            .into_iter()
            .filter(|l| !self.should_skip_line(l))
            .map(|l| {
                if is_separator_line(&l) {
                    String::new()
                } else {
                    l.trim_end().to_string()
                }
            })
            .collect();

        if !lines.iter().any(|l| l.chars().any(char::is_alphanumeric)) {
            return String::new();
        }

        let min_indent = lines
            .iter()
            .filter(|l| !l.is_empty())
            .map(|l| leading_spaces(l))
            .min()
            .unwrap_or(0);

        let joined = lines
            .into_iter()
            .map(|l| {
                if l.is_empty() {
                    l
                } else {
                    l[min_indent..].to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");

        joined.trim_matches('\n').to_string()
    }

    fn should_skip_line(&self, line: &str) -> bool {
        let trimmed = line.trim_start();
        self.comment_skip
            .iter()
            .any(|prefix| !prefix.is_empty() && trimmed.starts_with(prefix.as_str()))
    }

    fn line_end(&self, line: usize) -> usize {
        if line + 1 < self.line_starts.len() {
            self.line_starts[line + 1]
        } else {
            self.text.len()
        }
    }

    fn line_text<'b>(&self, src: &'b str, line: usize) -> &'b str {
        &src[self.line_starts[line]..self.line_end(line)]
    }

    fn column(&self, offset: usize) -> usize {
        let line_start = self.line_starts[self.line_of(offset)];
        let mut col = 0;
        for ch in self.text[line_start..offset].chars() {
            if ch == '\t' {
                col += TAB_WIDTH - (col % TAB_WIDTH);
            } else {
                col += 1;
            }
        }
        col
    }
}

fn is_blank(text: &str, from: usize, to: usize) -> bool {
    if from >= to || from >= text.len() {
        return true;
    }
    let end = to.min(text.len());
    text[from..end].trim().is_empty()
}

fn leading_spaces(s: &str) -> usize {
    s.len() - s.trim_start().len()
}

/// Attribute lines (`[[...]]`) or `template <...>` lines that can sit between a comment and a declaration.
fn is_prefix_line(line: &str) -> bool {
    let t = line.trim();
    if t.starts_with("[[") && t.ends_with("]]") {
        return true;
    }
    if let Some(rest) = t.strip_prefix("template") {
        let rest = rest.trim_start();
        if rest.starts_with('<') && rest.ends_with('>') {
            return true;
        }
    }
    false
}

/// Matches separator lines like `---`, `=== Title ===`, `***`, `-- Title --`.
fn is_separator_line(line: &str) -> bool {
    let t = line.trim_start();
    // Case 2: `-- <anything> --`
    if let Some(after_dash) = t.strip_prefix("--") {
        if after_dash.starts_with(|c: char| c.is_whitespace()) && after_dash.ends_with("--") {
            return true;
        }
    }
    // Case 1: 3+ separator chars followed by whitespace+anything or only separator/whitespace chars.
    let is_sep = |c: char| matches!(c, '-' | '=' | '*' | '#' | '~' | '_' | '/' | '+');
    let count = t.chars().take_while(|&c| is_sep(c)).count();
    if count >= 3 {
        let byte_len: usize = t.chars().take(count).map(char::len_utf8).sum();
        let rest = &t[byte_len..];
        if rest.is_empty()
            || rest.starts_with(|c: char| c.is_whitespace())
            || rest.chars().all(|c| is_sep(c) || c.is_whitespace())
        {
            return true;
        }
    }
    false
}

/// Strips `^//+!?<?` from a line comment.
fn strip_line_comment_prefix(raw: &str) -> &str {
    let s = raw.trim_start_matches('/');
    let s = s.strip_prefix('!').unwrap_or(s);
    s.strip_prefix('<').unwrap_or(s)
}

/// Strips trailing `\s{2,}//$` (right edge of a comment box).
fn strip_box_right_edge(s: &str) -> &str {
    if let Some(before) = s.strip_suffix("//") {
        let ws_count = before
            .chars()
            .rev()
            .take_while(|c| c.is_whitespace())
            .count();
        if ws_count >= 2 {
            let cut = before.trim_end().len();
            return &before[..cut];
        }
    }
    s
}

/// Strips `^/\*+[!<]?` and `\**/$` from a block comment.
fn strip_block_comment_delims(raw: &str) -> &str {
    let s = raw.strip_prefix("/*").unwrap_or(raw);
    let s = s.trim_start_matches('*');
    let s = s
        .strip_prefix('!')
        .or_else(|| s.strip_prefix('<'))
        .unwrap_or(s);
    let s = s.strip_suffix('/').unwrap_or(s);
    s.trim_end_matches('*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separator_lines_detected() {
        assert!(is_separator_line("-----"));
        assert!(is_separator_line("==== Section ===="));
        assert!(is_separator_line("--- Helpers"));
        assert!(is_separator_line("-- Section --"));
        assert!(!is_separator_line("Normal text"));
        assert!(!is_separator_line("-- not closed"));
    }

    #[test]
    fn prefix_lines_detected() {
        assert!(is_prefix_line("  [[nodiscard]]  "));
        assert!(is_prefix_line("template <typename T>"));
        assert!(!is_prefix_line("int x;"));
    }
}
