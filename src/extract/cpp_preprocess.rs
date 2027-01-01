//! Pre-parse text transforms and macro/attribute scanners for C++ headers.
//! Rules: docs/design/symbol-index.md ("Before the parse", "Audience") and config.md.

use crate::config::{Audience, Cpp};
use crate::extract::pattern::match_name;

/// Compiled macro patterns derived from `[cpp]` and `[audience]`.
pub struct MacroRules<'a> {
    pub cpp: &'a Cpp,
    pub audience: &'a Audience,
}

impl<'a> MacroRules<'a> {
    pub fn new(cpp: &'a Cpp, audience: &'a Audience) -> Self {
        Self { cpp, audience }
    }

    /// True if `ident` should be replaced with spaces before parsing and stripped from signatures.
    pub fn is_stripped(&self, ident: &str) -> bool {
        self.cpp.strip_macros.iter().any(|p| match_name(p, ident))
            || self.is_deprecated(ident)
            || self.audience_for_macro(ident).is_some()
            || self.audience_for_file_macro(ident).is_some()
    }

    pub fn is_deprecated(&self, ident: &str) -> bool {
        self.cpp
            .deprecated_macros
            .iter()
            .any(|p| match_name(p, ident))
    }

    /// Returns the most public audience level matching a declaration macro `ident`.
    pub fn audience_for_macro(&self, ident: &str) -> Option<&'a str> {
        for level in &self.audience.levels {
            if let Some(macros) = self.audience.macros.get(level) {
                if macros.iter().any(|p| match_name(p, ident)) {
                    return Some(level.as_str());
                }
            }
        }
        None
    }

    /// Returns the most public audience level matching a file-level macro `ident`.
    pub fn audience_for_file_macro(&self, ident: &str) -> Option<&'a str> {
        for level in &self.audience.levels {
            if let Some(macros) = self.audience.file_macros.get(level) {
                if macros.iter().any(|p| match_name(p, ident)) {
                    return Some(level.as_str());
                }
            }
        }
        None
    }
}

pub fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

pub fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Normalizes UTF-8 BOM and CRLF/CR line endings to LF for deterministic offsets and output.
pub fn normalize_source(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            out.push('\n');
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Checks if the file contains a standalone `[audience.file_macros]` line.
/// Returns the most public matching audience level if any.
pub fn detect_file_audience<'a>(text: &str, rules: &MacroRules<'a>) -> Option<&'a str> {
    let mut best: Option<(usize, &'a str)> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || !trimmed.bytes().all(is_ident_continue) {
            continue;
        }
        if let Some(level) = rules.audience_for_file_macro(trimmed) {
            let rank = rules
                .audience
                .levels
                .iter()
                .position(|l| l == level)
                .unwrap_or(usize::MAX);
            if best.is_none_or(|(b_rank, _)| rank < b_rank) {
                best = Some((rank, level));
            }
        }
    }
    best.map(|(_, lvl)| lvl)
}

/// Checks if `name` is `#undef`'d anywhere in `text`.
pub fn is_undefed(text: &str, name: &str) -> bool {
    for line in text.lines() {
        let rest = line.trim_start_matches([' ', '\t']);
        let Some(rest) = rest.strip_prefix('#') else {
            continue;
        };
        let rest = rest.trim_start_matches([' ', '\t']);
        let Some(rest) = rest.strip_prefix("undef") else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim_start_matches([' ', '\t']);
        let end = rest.bytes().take_while(|&b| is_ident_continue(b)).count();
        if &rest[..end] == name {
            return true;
        }
    }
    false
}

/// Expands single-parameter local macros (`#define NAME(PARAM) ...` followed later by `#undef NAME`)
/// where a line calls `NAME(Arg);`. The expansion stays on one line so trailing comments and line
/// numbers are preserved.
pub fn expand_local_macros(text: &str) -> String {
    let defs = find_local_macros(text);
    if defs.is_empty() {
        return text.to_string();
    }

    let mut current = text.to_string();
    for def in defs {
        let mut out = String::with_capacity(current.len());
        for (idx, line) in current.split('\n').enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            if let Some(expanded) = try_expand_call_line(line, &def) {
                out.push_str(&expanded);
            } else {
                out.push_str(line);
            }
        }
        current = out;
    }
    current
}

struct LocalMacro {
    name: String,
    param: String,
    body: String,
}

fn find_local_macros(text: &str) -> Vec<LocalMacro> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut macros = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start_matches([' ', '\t']);
        if let Some(after_hash) = trimmed.strip_prefix('#') {
            let after_hash = after_hash.trim_start_matches([' ', '\t']);
            if let Some(after_def) = after_hash.strip_prefix("define") {
                if after_def.starts_with([' ', '\t']) {
                    let after_def = after_def.trim_start_matches([' ', '\t']);
                    if let Some((name, param, first_body)) = parse_single_param_define(after_def) {
                        let mut body_parts = Vec::new();
                        let mut cur = first_body;
                        let mut end_idx = i;
                        loop {
                            if let Some(stripped) = cur.strip_suffix('\\') {
                                body_parts.push(stripped.trim());
                                if end_idx + 1 < lines.len() {
                                    end_idx += 1;
                                    cur = lines[end_idx];
                                } else {
                                    break;
                                }
                            } else {
                                body_parts.push(cur.trim());
                                break;
                            }
                        }
                        // Check if `#undef <name>` appears later in the file.
                        let rest_after = lines[end_idx + 1..].join("\n");
                        if is_undefed(&rest_after, name) {
                            let body = body_parts
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ");
                            macros.push(LocalMacro {
                                name: name.to_string(),
                                param: param.to_string(),
                                body,
                            });
                        }
                        i = end_idx + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    macros
}

fn parse_single_param_define(s: &str) -> Option<(&str, &str, &str)> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || !is_ident_start(bytes[0]) {
        return None;
    }
    let name_end = bytes.iter().take_while(|&&b| is_ident_continue(b)).count();
    let name = &s[..name_end];
    if bytes.get(name_end) != Some(&b'(') {
        return None;
    }
    let after_open = &s[name_end + 1..];
    let p_bytes = after_open.as_bytes();
    if p_bytes.is_empty() || !is_ident_start(p_bytes[0]) {
        return None;
    }
    let param_end = p_bytes
        .iter()
        .take_while(|&&b| is_ident_continue(b))
        .count();
    let param = &after_open[..param_end];
    if p_bytes.get(param_end) != Some(&b')') {
        return None;
    }
    let body = &after_open[param_end + 1..];
    Some((name, param, body))
}

fn try_expand_call_line(line: &str, def: &LocalMacro) -> Option<String> {
    let indent_len = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let indent = &line[..indent_len];
    let rest = &line[indent_len..];
    let after_name = rest.strip_prefix(&def.name)?;
    let after_open = after_name.strip_prefix('(')?;
    let arg_end = after_open
        .bytes()
        .take_while(|&b| is_ident_continue(b))
        .count();
    if arg_end == 0 {
        return None;
    }
    let arg = &after_open[..arg_end];
    let after_close = after_open[arg_end..].strip_prefix(')')?;
    if !after_close.starts_with(';') {
        return None;
    }
    let expanded_body = replace_whole_word(&def.body, &def.param, arg);
    Some(format!("{indent}{expanded_body}{after_close}"))
}

fn replace_whole_word(text: &str, word: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_start(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let ident = &text[start..i];
            if ident == word {
                out.push_str(replacement);
            } else {
                out.push_str(ident);
            }
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Replaces configured macros and conditional `#if` initializers with spaces of equal byte length,
/// preserving `\n` so every byte offset and line number matches the original text.
pub fn sanitize_for_parse(text: &str, rules: &MacroRules<'_>) -> String {
    let mut buf = text.as_bytes().to_vec();
    blank_macros(&mut buf, text, rules);
    blank_conditional_values(&mut buf);
    // Only ASCII bytes were replaced with b' ', so UTF-8 validity is preserved.
    String::from_utf8(buf).expect("sanitized buffer remains valid UTF-8")
}

/// Removes configured macros (and any whitespace immediately after them) from a signature slice.
pub fn strip_macros_from_signature(sig: &str, rules: &MacroRules<'_>) -> String {
    let spans = find_macro_spans(sig, rules, false);
    if spans.is_empty() {
        return sig.trim().to_string();
    }
    let bytes = sig.as_bytes();
    let mut out = String::with_capacity(sig.len());
    let mut pos = 0;
    for (start, end) in spans {
        if start < pos {
            continue;
        }
        out.push_str(&sig[pos..start]);
        let mut next = end;
        while next < bytes.len() && bytes[next].is_ascii_whitespace() {
            next += 1;
        }
        pos = next;
    }
    out.push_str(&sig[pos..]);
    out.trim().to_string()
}

/// Scans `snippet` (typically from the line start of a declaration up to its body) for
/// `[audience.macros]`. Returns the most public matched level.
pub fn detect_declaration_audience<'a>(snippet: &str, rules: &MacroRules<'a>) -> Option<&'a str> {
    let mut best: Option<(usize, &'a str)> = None;
    for_each_code_ident(snippet, false, |ident, _| {
        if let Some(level) = rules.audience_for_macro(ident) {
            let rank = rules
                .audience
                .levels
                .iter()
                .position(|l| l == level)
                .unwrap_or(usize::MAX);
            if best.is_none_or(|(b_rank, _)| rank < b_rank) {
                best = Some((rank, level));
            }
        }
    });
    best.map(|(_, lvl)| lvl)
}

/// Scans `snippet` (from the line start of a declaration up to its body) for `[[deprecated(...)]]`
/// or any macro matching `cpp.deprecated_macros`.
/// Returns `Some(message)` (empty string when no message is given) or `None`.
pub fn detect_deprecation(snippet: &str, rules: &MacroRules<'_>) -> Option<String> {
    // Check C++14 [[deprecated]] / [[deprecated("msg")]] and deprecated macros in order of appearance.
    let bytes = snippet.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = skip_comment_or_string(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b'[' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            if let Some((msg, _next)) = parse_cpp_deprecated_attr(snippet, i) {
                return Some(msg);
            } else {
                i += 2;
                continue;
            }
        }
        if is_ident_start(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let ident = &snippet[start..i];
            if rules.is_deprecated(ident) {
                if bytes.get(i) == Some(&b'(') {
                    if let Some(close) = find_matching_paren(bytes, i) {
                        let args = &snippet[i + 1..close];
                        let msg = first_string_literal(args).unwrap_or_default();
                        return Some(msg);
                    }
                }
                return Some(String::new());
            }
            continue;
        }
        i += 1;
    }
    None
}

fn parse_cpp_deprecated_attr(text: &str, open_idx: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    // Find closing `]]` respecting strings.
    let mut i = open_idx + 2;
    let mut close_idx = None;
    while i + 1 < bytes.len() {
        if let Some(next) = skip_comment_or_string(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b']' && bytes[i + 1] == b']' {
            close_idx = Some(i);
            break;
        }
        i += 1;
    }
    let close = close_idx?;
    let inner = &text[open_idx + 2..close];
    let ibytes = inner.as_bytes();
    let mut j = 0;
    while j < ibytes.len() {
        if let Some(next) = skip_comment_or_string(ibytes, j) {
            j = next;
            continue;
        }
        if is_ident_start(ibytes[j]) {
            let start = j;
            j += 1;
            while j < ibytes.len() && is_ident_continue(ibytes[j]) {
                j += 1;
            }
            if &inner[start..j] == "deprecated" {
                let mut k = j;
                while k < ibytes.len() && ibytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if ibytes.get(k) == Some(&b'(') {
                    if let Some(p_end) = find_matching_paren(ibytes, k) {
                        let msg = first_string_literal(&inner[k + 1..p_end]).unwrap_or_default();
                        return Some((msg, close + 2));
                    }
                }
                return Some((String::new(), close + 2));
            }
            continue;
        }
        j += 1;
    }
    None
}

/// Extracts and unescapes the first C++ string literal (including adjacent concatenated literals)
/// in `args` before the first top-level comma.
fn first_string_literal(args: &str) -> Option<String> {
    let bytes = args.as_bytes();
    let mut i = 0;
    let mut result = String::new();
    let mut found = false;
    while i < bytes.len() {
        match bytes[i] {
            b',' if !found => return None,
            b',' => break,
            b'"' => {
                found = true;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        match bytes[i] {
                            b'n' => result.push('\n'),
                            b't' => result.push('\t'),
                            b'r' => result.push('\r'),
                            b'\\' => result.push('\\'),
                            b'"' => result.push('"'),
                            other => {
                                result.push('\\');
                                result.push(other as char);
                            }
                        }
                        i += 1;
                    } else {
                        let ch = args[i..].chars().next().unwrap();
                        result.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
            }
            _ if found => break,
            _ => {
                i += 1;
            }
        }
    }
    found.then_some(result)
}

fn blank_macros(buf: &mut [u8], text: &str, rules: &MacroRules<'_>) {
    for (start, end) in find_macro_spans(text, rules, true) {
        for b in &mut buf[start..end] {
            if *b != b'\n' && *b != b'\r' {
                *b = b' ';
            }
        }
    }
}

/// Finds `(start, end)` byte spans of configured macros (plus any immediately attached `(...)`).
/// When `skip_preproc_name` is true, skips the macro name in `#define NAME` (and `#undef`/`#ifdef`/`#ifndef`).
fn find_macro_spans(
    text: &str,
    rules: &MacroRules<'_>,
    skip_preproc_name: bool,
) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    for_each_code_ident(text, skip_preproc_name, |ident, (start, end)| {
        if !rules.is_stripped(ident) {
            return;
        }
        let mut span_end = end;
        if bytes.get(end) == Some(&b'(') {
            if let Some(close) = find_matching_paren(bytes, end) {
                span_end = close + 1;
            }
        }
        spans.push((start, span_end));
    });
    spans
}

/// Calls `f(ident, (start, end))` for each identifier outside comments and string/char literals.
/// When `skip_preproc_name` is true, skips the defined/tested identifier directly after `#define`,
/// `#undef`, `#ifdef`, `#ifndef`.
fn for_each_code_ident<F>(text: &str, skip_preproc_name: bool, mut f: F)
where
    F: FnMut(&str, (usize, usize)),
{
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut at_line_start = true;

    while i < bytes.len() {
        if let Some(next) = skip_comment_or_string(bytes, i) {
            // Check if a newline occurred inside comment/string.
            if bytes[i..next].contains(&b'\n') {
                at_line_start = false;
            }
            if bytes.get(next.saturating_sub(1)) == Some(&b'\n') {
                at_line_start = true;
            }
            i = next;
            continue;
        }

        let b = bytes[i];
        if b == b'\n' {
            at_line_start = true;
            i += 1;
            continue;
        }
        if b == b' ' || b == b'\t' || b == b'\r' {
            i += 1;
            continue;
        }

        if b == b'#' && at_line_start && skip_preproc_name {
            at_line_start = false;
            i += 1;
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            let dir_start = i;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let dir = &text[dir_start..i];
            if matches!(dir, "define" | "undef" | "ifdef" | "ifndef") {
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                    i += 1;
                }
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                // For `#define`, skip the rest of the macro definition (including `\` continuations)
                // so macro bodies aren't stripped as declarations.
                if dir == "define" {
                    while i < bytes.len() {
                        if bytes[i] == b'\n' {
                            let prev_backslash = i > 0 && bytes[i - 1] == b'\\';
                            i += 1;
                            if !prev_backslash {
                                at_line_start = true;
                                break;
                            }
                        } else {
                            i += 1;
                        }
                    }
                }
            }
            continue;
        }

        at_line_start = false;
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            f(&text[start..i], (start, i));
        } else {
            i += 1;
        }
    }
}

/// Skips a C++ line comment, block comment, string literal (including raw string `R"d(...)d"`),
/// or character literal starting at `i`. Returns the byte offset immediately after it.
fn skip_comment_or_string(bytes: &[u8], i: usize) -> Option<usize> {
    if i >= bytes.len() {
        return None;
    }
    // Line comment
    if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
        let mut j = i + 2;
        while j < bytes.len() && bytes[j] != b'\n' {
            j += 1;
        }
        return Some(j);
    }
    // Block comment
    if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
        let mut j = i + 2;
        while j + 1 < bytes.len() {
            if bytes[j] == b'*' && bytes[j + 1] == b'/' {
                return Some(j + 2);
            }
            j += 1;
        }
        return Some(bytes.len());
    }
    // Raw string literal: R"delim(...)delim"
    if bytes[i] == b'R' && bytes.get(i + 1) == Some(&b'"') {
        let delim_start = i + 2;
        let mut j = delim_start;
        while j < bytes.len() && bytes[j] != b'(' && bytes[j] != b'\n' && j - delim_start <= 16 {
            j += 1;
        }
        if bytes.get(j) == Some(&b'(') {
            let delim = &bytes[delim_start..j];
            j += 1;
            while j < bytes.len() {
                if bytes[j] == b')'
                    && j + 1 + delim.len() < bytes.len()
                    && &bytes[j + 1..j + 1 + delim.len()] == delim
                    && bytes[j + 1 + delim.len()] == b'"'
                {
                    return Some(j + 2 + delim.len());
                }
                j += 1;
            }
            return Some(bytes.len());
        }
    }
    // Regular string literal
    if bytes[i] == b'"' {
        let mut j = i + 1;
        while j < bytes.len() {
            if bytes[j] == b'\\' {
                j += 2;
                continue;
            }
            if bytes[j] == b'"' {
                return Some(j + 1);
            }
            j += 1;
        }
        return Some(bytes.len());
    }
    // Char literal (avoid C++14 digit separator `1'000` by checking previous byte)
    if bytes[i] == b'\'' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
        let mut j = i + 1;
        while j < bytes.len() {
            if bytes[j] == b'\\' {
                j += 2;
                continue;
            }
            if bytes[j] == b'\'' {
                return Some(j + 1);
            }
            if bytes[j] == b'\n' {
                return Some(j);
            }
            j += 1;
        }
        return Some(bytes.len());
    }
    None
}

/// Finds the matching `)` for `(` at `open_idx`, respecting nested parens, strings, and comments.
fn find_matching_paren(bytes: &[u8], open_idx: usize) -> Option<usize> {
    if bytes.get(open_idx) != Some(&b'(') {
        return None;
    }
    let mut depth = 1usize;
    let mut i = open_idx + 1;
    while i < bytes.len() {
        if let Some(next) = skip_comment_or_string(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Replaces `= \n #if ... \n #endif` initializer blocks with spaces (keeping `\n`) so tree-sitter
/// can still parse the enclosing declaration.
fn blank_conditional_values(buf: &mut [u8]) {
    let mut i = 0;
    while i < buf.len() {
        if let Some(next) = skip_comment_or_string(buf, i) {
            i = next;
            continue;
        }
        if buf[i] == b'=' {
            let eq_pos = i;
            let mut j = i + 1;
            while j < buf.len() && (buf[j] == b' ' || buf[j] == b'\t') {
                j += 1;
            }
            if buf.get(j) == Some(&b'\n') {
                let mut k = j + 1;
                while k < buf.len() && (buf[k] == b' ' || buf[k] == b'\t') {
                    k += 1;
                }
                if starts_with_preproc(buf, k, b"if") {
                    if let Some(endif_end) = find_matching_endif(buf, k) {
                        for b in &mut buf[eq_pos..endif_end] {
                            if *b != b'\n' && *b != b'\r' {
                                *b = b' ';
                            }
                        }
                        // If the semicolon was inside the #if/#else branches rather than after
                        // #endif, place a `;` at the end of the blanked span so tree-sitter does
                        // not merge the next declaration into this one.
                        let mut after = endif_end;
                        while after < buf.len() && buf[after].is_ascii_whitespace() {
                            after += 1;
                        }
                        if buf.get(after) != Some(&b';') && endif_end > eq_pos {
                            buf[endif_end - 1] = b';';
                        }
                        i = endif_end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
}

fn starts_with_preproc(buf: &[u8], pos: usize, kw: &[u8]) -> bool {
    if buf.get(pos) != Some(&b'#') {
        return false;
    }
    let mut j = pos + 1;
    while j < buf.len() && (buf[j] == b' ' || buf[j] == b'\t') {
        j += 1;
    }
    buf.get(j..j + kw.len()) == Some(kw)
}

fn find_matching_endif(buf: &[u8], first_if_pos: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut line_start = first_if_pos;
    // Rewind to actual start of line if needed.
    while line_start > 0 && buf[line_start - 1] != b'\n' {
        line_start -= 1;
    }

    while line_start < buf.len() {
        let mut line_end = line_start;
        while line_end < buf.len() && buf[line_end] != b'\n' {
            line_end += 1;
        }
        let mut p = line_start;
        while p < line_end && (buf[p] == b' ' || buf[p] == b'\t') {
            p += 1;
        }
        if p < line_end && buf[p] == b'#' {
            p += 1;
            while p < line_end && (buf[p] == b' ' || buf[p] == b'\t') {
                p += 1;
            }
            let kw_start = p;
            while p < line_end && is_ident_continue(buf[p]) {
                p += 1;
            }
            match &buf[kw_start..p] {
                b"if" | b"ifdef" | b"ifndef" => depth += 1,
                b"endif" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(p);
                    }
                }
                _ => {}
            }
        }
        if line_end == buf.len() {
            break;
        }
        line_start = line_end + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_local_single_param_macro_on_one_line() {
        let src = "\
#define HANDLE(Name) \\\n    struct Name { uint32_t id = 0; }\n\
HANDLE(Buffer); // gpu buffer\n\
#undef HANDLE\n";
        let out = expand_local_macros(src);
        assert!(out.contains("struct Name { uint32_t id = 0; }"));
        assert!(out.contains("struct Buffer { uint32_t id = 0; }; // gpu buffer"));
    }

    #[test]
    fn sanitizes_macros_preserving_offsets_and_keeping_define() {
        let cpp = Cpp {
            strip_macros: vec!["MY_*_API".into(), "MY_NODISCARD".into()],
            deprecated_macros: vec!["MY_DEPRECATED".into()],
            ..Default::default()
        };
        let mut audience = Audience::default();
        audience
            .macros
            .insert("public".into(), vec!["MY_PUBLIC".into()]);
        let rules = MacroRules::new(&cpp, &audience);

        let src = "#define MY_PUBLIC\nMY_PUBLIC MY_CORE_API MY_DEPRECATED(\"old\") void Foo();\n";
        let san = sanitize_for_parse(src, &rules);
        assert_eq!(san.len(), src.len());
        assert!(san.starts_with("#define MY_PUBLIC\n"));
        assert!(san.contains("void Foo();"));
        assert!(!san[18..].contains("MY_CORE_API"));
        assert!(!san[18..].contains("MY_DEPRECATED"));
    }

    #[test]
    fn detects_deprecated_attribute_and_macro() {
        let cpp = Cpp {
            deprecated_macros: vec!["MY_DEPRECATED".into(), "MY_DEPRECATED_*".into()],
            ..Default::default()
        };
        let audience = Audience::default();
        let rules = MacroRules::new(&cpp, &audience);

        assert_eq!(
            detect_deprecation("[[deprecated(\"Use NewFn\")]] void Old();", &rules),
            Some("Use NewFn".into())
        );
        assert_eq!(
            detect_deprecation("[[deprecated]] void Old();", &rules),
            Some(String::new())
        );
        assert_eq!(
            detect_deprecation(
                "MY_DEPRECATED(\"Use Send(const Packet&).\") bool Send();",
                &rules
            ),
            Some("Use Send(const Packet&).".into())
        );
        assert_eq!(
            detect_deprecation("MY_DEPRECATED_SINCE(\"1.4\", \"Gone\") int x;", &rules),
            Some("1.4".into())
        );
        assert_eq!(detect_deprecation("void Fresh();", &rules), None);
    }

    #[test]
    fn blanks_conditional_initializer() {
        let cpp = Cpp::default();
        let audience = Audience::default();
        let rules = MacroRules::new(&cpp, &audience);
        let src =
            "constexpr bool kEnabled =\n#if defined(FOO)\n    true;\n#else\n    false;\n#endif\n";
        let san = sanitize_for_parse(src, &rules);
        assert_eq!(san.len(), src.len());
        assert_eq!(san.matches('\n').count(), src.matches('\n').count());
        assert!(!san.contains("#if"));
        assert!(san.starts_with("constexpr bool kEnabled "));
    }
}
