//! Tree-sitter C# extractor.
//! Rules: docs/design/symbol-index.md ("C# rules", "Stable id", "Structure", "Audience").

use std::collections::{HashMap, HashSet};
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

use crate::config::Config;
use crate::extract::pattern::{match_name, match_name_icase};
use crate::extract::text::{
    access_name, collapse_whitespace, find_named_child, has_named_child, normalize_source,
    normalize_type_spacing, qualify, safe_slice, strip_starred_line,
};
use crate::extract::xml_doc;
use crate::extract::{ExtractResult, FileContext, RawImport};
use crate::symbols::{Access, Parameter, SourceLocation, Symbol, SymbolKind};

const COMMENT_QUERY: &str = "[(documentation_comment) @doc (comment) @comment]";
const USING_QUERY: &str = "(using_directive) @u";
const MAX_PREPROC_BRANCH_PASSES: usize = 16;

/// Reusable C# parser and compiled tree-sitter queries.
pub struct CsharpExtractor {
    parser: Parser,
    comment_query: Query,
    using_query: Query,
}

impl CsharpExtractor {
    pub fn new() -> Result<Self, String> {
        let language: Language = tree_sitter_c_sharp::LANGUAGE.into();
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|e| format!("csharp parser init: {e}"))?;
        let comment_query = Query::new(&language, COMMENT_QUERY)
            .map_err(|e| format!("csharp comment query: {e}"))?;
        let using_query =
            Query::new(&language, USING_QUERY).map_err(|e| format!("csharp using query: {e}"))?;
        Ok(Self {
            parser,
            comment_query,
            using_query,
        })
    }

    /// Extracts unmerged symbols and raw `using` namespace imports from one C# source file.
    pub fn extract(&mut self, file: &FileContext<'_>) -> Result<ExtractResult, String> {
        let normalized = normalize_source(file.text);
        if normalized.trim().is_empty() {
            return Ok(ExtractResult::default());
        }

        let directives = scan_preproc_directives(&normalized);
        let has_else_or_elif = directives
            .iter()
            .any(|d| matches!(d.kind, DirectiveKind::Elif | DirectiveKind::Else));

        if !has_else_or_elif {
            return self.extract_source(&normalized, file);
        }

        // Fast multi-branch path: blank `#if`/`#elif`/`#else`/`#endif` directive lines with spaces
        // of identical byte length so tree-sitter-c-sharp parses all branches in one pass with
        // preserved byte offsets and line numbers.
        let blanked = blank_all_directives(&normalized, &directives);
        let Some(blanked_tree) = self.parser.parse(&blanked, None) else {
            return Err(format!("csharp parse failed: {}", file.file_path));
        };
        if !blanked_tree.root_node().has_error() {
            return Ok(self.extract_from_tree(&blanked, blanked_tree.root_node(), file));
        }

        // If blanking introduced syntax errors (e.g. split class header or split braces across
        // `#if`/`#else`), parse each branch combination separately with inactive branches blanked.
        let raw_tree = self.parser.parse(&normalized, None);
        let raw_has_error = raw_tree.as_ref().is_none_or(|t| t.root_node().has_error());
        if raw_has_error {
            // The source itself is damaged; extract what we can from the blanked parse without panicking.
            return Ok(self.extract_from_tree(&blanked, blanked_tree.root_node(), file));
        }

        let max_branches = max_branch_count(&directives).clamp(1, MAX_PREPROC_BRANCH_PASSES);
        let mut combined = ExtractResult::default();
        for branch_idx in 0..max_branches {
            let variant = select_preproc_branch(&normalized, &directives, branch_idx);
            if let Some(tree) = self.parser.parse(&variant, None) {
                let part = self.extract_from_tree(&variant, tree.root_node(), file);
                combined.symbols.extend(part.symbols);
                combined.imports.extend(part.imports);
            }
        }
        Ok(combined)
    }

    fn extract_source(
        &mut self,
        source: &str,
        file: &FileContext<'_>,
    ) -> Result<ExtractResult, String> {
        let Some(tree) = self.parser.parse(source, None) else {
            return Err(format!("csharp parse failed: {}", file.file_path));
        };
        Ok(self.extract_from_tree(source, tree.root_node(), file))
    }

    fn extract_from_tree(
        &self,
        source: &str,
        root: Node<'_>,
        file: &FileContext<'_>,
    ) -> ExtractResult {
        let imports = collect_imports(source, root, &self.using_query);
        let comments = CsharpComments::new(
            source,
            root,
            &self.comment_query,
            &file.config.csharp.comment_skip,
        );
        let file_attr_audience = detect_file_audience(source, root, file.config);
        let file_audience = file
            .forced_audience
            .or(file_attr_audience)
            .unwrap_or(file.default_audience);

        let mut ctx = CsContext {
            text: source,
            comments: &comments,
            config: file.config,
            file_path: file.file_path,
            header: file.header,
            module: file.module,
            file_audience,
            forced_audience: file.forced_audience,
            symbols: Vec::new(),
        };

        walk_container(&mut ctx, root, "");

        ExtractResult {
            symbols: ctx.symbols,
            imports,
            diagnostics: Vec::new(),
        }
    }
}

struct CsContext<'a> {
    text: &'a str,
    comments: &'a CsharpComments<'a>,
    config: &'a Config,
    file_path: &'a str,
    header: &'a str,
    module: &'a str,
    file_audience: &'a str,
    forced_audience: Option<&'a str>,
    symbols: Vec<Symbol>,
}

impl<'a> CsContext<'a> {
    fn slice(&self, start: usize, end: usize) -> &'a str {
        safe_slice(self.text, start, end)
    }

    fn node_text(&self, node: Node<'_>) -> &'a str {
        self.slice(node.start_byte(), node.end_byte())
    }

    fn is_access_allowed(&self, access: Access) -> bool {
        let name = access_name(access);
        self.config.csharp.access.iter().any(|a| a == name)
    }

    fn is_excluded_namespace(&self, ns_name: &str) -> bool {
        let patterns = &self.config.csharp.exclude_namespaces;
        if patterns.is_empty() {
            return false;
        }
        if patterns.iter().any(|p| match_name_icase(p, ns_name)) {
            return true;
        }
        ns_name
            .split('.')
            .any(|seg| patterns.iter().any(|p| match_name_icase(p, seg.trim())))
    }

    fn resolve_audience(&self, attr_audience: Option<&str>, inherited: &str) -> String {
        if let Some(forced) = self.forced_audience {
            return forced.to_string();
        }
        if let Some(marked) = attr_audience {
            return marked.to_string();
        }
        inherited.to_string()
    }

    fn location(&self, start: usize) -> SourceLocation {
        SourceLocation {
            file: self.file_path.to_string(),
            line: self.comments.line_number(start),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
    Namespace,
    ClassOrStruct,
    Interface,
}

#[derive(Default)]
struct AttrMeta {
    deprecated: Option<String>,
    audience: Option<String>,
}

fn normalize_namespace_name(raw: &str) -> String {
    raw.split('.')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}

// ---------------------------------------------------------------------------
// Preprocessor `#if` / `#elif` / `#else` / `#endif` scanner (Rule 9)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirectiveKind {
    If,
    Elif,
    Else,
    Endif,
}

#[derive(Debug, Clone, Copy)]
struct PreprocDirective {
    kind: DirectiveKind,
    line_start: usize,
    line_end: usize,
}

/// Scans line-start C# `#if`/`#elif`/`#else`/`#endif` directives outside strings and comments.
fn scan_preproc_directives(text: &str) -> Vec<PreprocDirective> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut in_block_comment = false;
    let mut in_verbatim_string = false;
    let mut raw_string_quotes = 0usize;

    while i < len {
        let line_start = i;
        let line_end = match text[i..].find('\n') {
            Some(rel) => i + rel,
            None => len,
        };

        if !in_block_comment && !in_verbatim_string && raw_string_quotes == 0 {
            let trimmed = text[line_start..line_end].trim_start();
            if let Some(after_hash) = trimmed.strip_prefix('#') {
                let word = after_hash
                    .trim_start()
                    .split(|c: char| !c.is_ascii_alphabetic())
                    .next()
                    .unwrap_or("");
                let kind = match word {
                    "if" => Some(DirectiveKind::If),
                    "elif" => Some(DirectiveKind::Elif),
                    "else" => Some(DirectiveKind::Else),
                    "endif" => Some(DirectiveKind::Endif),
                    _ => None,
                };
                if let Some(kind) = kind {
                    out.push(PreprocDirective {
                        kind,
                        line_start,
                        line_end,
                    });
                    i = if line_end < len { line_end + 1 } else { len };
                    continue;
                }
            }
        }

        // Advance lexical state across this line so directives inside strings/comments are ignored.
        let mut p = line_start;
        while p < line_end {
            if in_block_comment {
                if bytes[p] == b'*' && p + 1 < line_end && bytes[p + 1] == b'/' {
                    in_block_comment = false;
                    p += 2;
                } else {
                    p += 1;
                }
                continue;
            }
            if raw_string_quotes > 0 {
                if bytes[p] == b'"' {
                    let mut count = 0;
                    while p + count < line_end && bytes[p + count] == b'"' {
                        count += 1;
                    }
                    if count >= raw_string_quotes {
                        raw_string_quotes = 0;
                    }
                    p += count;
                } else {
                    p += 1;
                }
                continue;
            }
            if in_verbatim_string {
                if bytes[p] == b'"' {
                    if p + 1 < line_end && bytes[p + 1] == b'"' {
                        p += 2;
                    } else {
                        in_verbatim_string = false;
                        p += 1;
                    }
                } else {
                    p += 1;
                }
                continue;
            }

            // Normal code state.
            if bytes[p] == b'/' && p + 1 < line_end {
                if bytes[p + 1] == b'/' {
                    break; // rest of line is line comment
                }
                if bytes[p + 1] == b'*' {
                    in_block_comment = true;
                    p += 2;
                    continue;
                }
            }
            if bytes[p] == b'\'' {
                p += 1;
                while p < line_end {
                    if bytes[p] == b'\\' {
                        p = (p + 2).min(line_end);
                    } else if bytes[p] == b'\'' {
                        p += 1;
                        break;
                    } else {
                        p += 1;
                    }
                }
                continue;
            }
            if bytes[p] == b'@' && p + 1 < line_end && bytes[p + 1] == b'"' {
                in_verbatim_string = true;
                p += 2;
                continue;
            }
            if bytes[p] == b'$' {
                // Skip leading `$` run for interpolated verbatim (`$@"`) or interpolated raw (`$"""`).
                let mut q = p;
                while q < line_end && bytes[q] == b'$' {
                    q += 1;
                }
                if q < line_end && bytes[q] == b'@' && q + 1 < line_end && bytes[q + 1] == b'"' {
                    in_verbatim_string = true;
                    p = q + 2;
                    continue;
                }
                if q + 2 < line_end
                    && bytes[q] == b'"'
                    && bytes[q + 1] == b'"'
                    && bytes[q + 2] == b'"'
                {
                    let mut count = 0;
                    while q + count < line_end && bytes[q + count] == b'"' {
                        count += 1;
                    }
                    raw_string_quotes = count;
                    p = q + count;
                    continue;
                }
            }
            if bytes[p] == b'"' {
                let mut count = 0;
                while p + count < line_end && bytes[p + count] == b'"' {
                    count += 1;
                }
                if count >= 3 {
                    raw_string_quotes = count;
                    p += count;
                    continue;
                }
                // Normal single-line string literal.
                p += 1;
                while p < line_end {
                    if bytes[p] == b'\\' {
                        p = (p + 2).min(line_end);
                    } else if bytes[p] == b'"' {
                        p += 1;
                        break;
                    } else {
                        p += 1;
                    }
                }
                continue;
            }
            p += 1;
        }

        i = if line_end < len { line_end + 1 } else { len };
    }

    out
}

fn blank_all_directives(text: &str, directives: &[PreprocDirective]) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for d in directives {
        for b in &mut bytes[d.line_start..d.line_end] {
            *b = b' ';
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

fn max_branch_count(directives: &[PreprocDirective]) -> usize {
    let mut stack: Vec<usize> = Vec::new();
    let mut best = 1usize;
    for d in directives {
        match d.kind {
            DirectiveKind::If => stack.push(1),
            DirectiveKind::Elif | DirectiveKind::Else => {
                if let Some(top) = stack.last_mut() {
                    *top += 1;
                    best = best.max(*top);
                }
            }
            DirectiveKind::Endif => {
                stack.pop();
            }
        }
    }
    best
}

/// Keeps branch `target_branch` (or branch 0 if a block has fewer branches) for every `#if` block
/// and replaces directive lines and inactive branches with spaces while preserving `\n` bytes.
fn select_preproc_branch(
    text: &str,
    directives: &[PreprocDirective],
    target_branch: usize,
) -> String {
    // First compute total branch count per `#if` block so blocks with fewer branches than
    // `target_branch` fall back to branch 0.
    let mut total_branches: HashMap<usize, usize> = HashMap::new();
    let mut open_stack: Vec<(usize, usize)> = Vec::new();
    for (idx, d) in directives.iter().enumerate() {
        match d.kind {
            DirectiveKind::If => open_stack.push((idx, 1)),
            DirectiveKind::Elif | DirectiveKind::Else => {
                if let Some((_, count)) = open_stack.last_mut() {
                    *count += 1;
                }
            }
            DirectiveKind::Endif => {
                if let Some((start_idx, count)) = open_stack.pop() {
                    total_branches.insert(start_idx, count);
                }
            }
        }
    }
    for (start_idx, count) in open_stack {
        total_branches.insert(start_idx, count);
    }

    let mut bytes = text.as_bytes().to_vec();
    let mut state: Vec<(usize, usize)> = Vec::new(); // (current_branch, selected_branch)
    let mut cursor = 0usize;

    let blank_span = |buf: &mut [u8], from: usize, to: usize| {
        for b in &mut buf[from..to] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };

    for (idx, d) in directives.iter().enumerate() {
        let active = state.iter().all(|&(cur, sel)| cur == sel);
        if !active && cursor < d.line_start {
            blank_span(&mut bytes, cursor, d.line_start);
        }
        // Blank the directive line itself.
        blank_span(&mut bytes, d.line_start, d.line_end);
        cursor = d.line_end;

        match d.kind {
            DirectiveKind::If => {
                let count = total_branches.get(&idx).copied().unwrap_or(1);
                let sel = if target_branch < count {
                    target_branch
                } else {
                    0
                };
                state.push((0, sel));
            }
            DirectiveKind::Elif | DirectiveKind::Else => {
                if let Some((cur, _)) = state.last_mut() {
                    *cur += 1;
                }
            }
            DirectiveKind::Endif => {
                state.pop();
            }
        }
    }

    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

// ---------------------------------------------------------------------------
// Imports (`using` directives, Rule 8)
// ---------------------------------------------------------------------------

fn collect_imports(source: &str, root: Node<'_>, query: &Query) -> Vec<RawImport> {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, root, source.as_bytes());
    let mut imports = Vec::new();
    while let Some(m) = matches.next() {
        for cap in m.captures() {
            let node = cap.node;
            // Alias directives (`using Foo = Bar.Baz;`) set field `name`; Rule 8 excludes aliases.
            if node.child_by_field_name("name").is_some() {
                continue;
            }
            let mut nc = node.walk();
            for child in node.named_children(&mut nc) {
                if matches!(child.kind(), "comment" | "documentation_comment") {
                    continue;
                }
                let target = normalize_namespace_name(safe_slice(
                    source,
                    child.start_byte(),
                    child.end_byte(),
                ));
                if !target.is_empty() {
                    imports.push(RawImport {
                        target,
                        is_system: false,
                    });
                }
                break;
            }
        }
    }
    imports
}

// ---------------------------------------------------------------------------
// Comments (`///` XML doc comments + fallback `//` comments, Rule 6)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct CommentSpan {
    start: usize,
    end: usize,
    start_line: usize,
    own_line: bool,
    is_line_comment: bool,
}

struct CsharpComments<'a> {
    text: &'a str,
    comment_skip: &'a [String],
    line_starts: Vec<usize>,
    doc_by_end_line: HashMap<usize, CommentSpan>,
    plain_by_end_line: HashMap<usize, CommentSpan>,
}

impl<'a> CsharpComments<'a> {
    fn new(text: &'a str, root: Node<'_>, query: &Query, comment_skip: &'a [String]) -> Self {
        let mut line_starts = vec![0usize];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }

        let mut comments = Self {
            text,
            comment_skip,
            line_starts,
            doc_by_end_line: HashMap::new(),
            plain_by_end_line: HashMap::new(),
        };
        comments.collect(root, query);
        comments
    }

    fn line_of(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(idx) => idx,
            Err(ins) => ins.saturating_sub(1),
        }
    }

    fn line_number(&self, offset: usize) -> u32 {
        (self.line_of(offset) + 1) as u32
    }

    fn line_end(&self, line: usize) -> usize {
        if line + 1 < self.line_starts.len() {
            self.line_starts[line + 1]
        } else {
            self.text.len()
        }
    }

    fn column_spaces(&self, offset: usize) -> usize {
        let line_start = self.line_starts[self.line_of(offset)];
        let prefix = safe_slice(self.text, line_start, offset);
        let mut col = 0;
        for ch in prefix.chars() {
            if ch == '\t' {
                col += 4 - (col % 4);
            } else {
                col += 1;
            }
        }
        col
    }

    fn collect(&mut self, root: Node<'_>, query: &Query) {
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, root, self.text.as_bytes());
        while let Some(m) = matches.next() {
            for cap in m.captures() {
                let node = cap.node;
                let start = node.start_byte();
                let mut end = node.end_byte();
                if start >= self.text.len() || end > self.text.len() || start >= end {
                    continue;
                }
                // `documentation_comment` in tree-sitter-c-sharp includes its trailing newline.
                let slice = safe_slice(self.text, start, end);
                let trimmed_len = slice.trim_end_matches(['\n', '\r']).len();
                if trimmed_len == 0 {
                    continue;
                }
                end = start + trimmed_len;

                let start_line = self.line_of(start);
                let end_line = self.line_of(end.saturating_sub(1).max(start));
                let own_line = is_blank(self.text, self.line_starts[start_line], start);
                let span = CommentSpan {
                    start,
                    end,
                    start_line,
                    own_line,
                    is_line_comment: safe_slice(self.text, start, end).starts_with("//"),
                };
                if node.kind() == "documentation_comment" {
                    self.doc_by_end_line.insert(end_line, span);
                } else {
                    self.plain_by_end_line.insert(end_line, span);
                }
            }
        }
    }

    /// Finds the doc comment directly above `decl_start`.
    /// `///` wins over `//`; `<inheritdoc/>` gives an empty comment without falling back to `//`.
    fn find(&self, decl_start: usize) -> String {
        let line = self.line_of(decl_start);
        if line == 0 || !is_blank(self.text, self.line_starts[line], decl_start) {
            return String::new();
        }

        let target_line = line - 1;

        // 1. Prefer `///` XML documentation comment directly above.
        if let Some(&doc) = self.doc_by_end_line.get(&target_line) {
            if doc.own_line {
                let raw = safe_slice(self.text, doc.start, doc.end);
                return xml_doc::parse_xml_doc(raw, self.comment_skip);
            }
        }

        // 2. Fallback to contiguous `//` lines (or a single block comment) directly above.
        let mut found = Vec::new();
        let mut cur_line: isize = target_line as isize;
        while cur_line >= 0 {
            let l = cur_line as usize;
            let Some(&comment) = self.plain_by_end_line.get(&l) else {
                break;
            };
            if !comment.own_line || !is_blank(self.text, comment.end, self.line_end(l)) {
                break;
            }
            if !comment.is_line_comment && !found.is_empty() {
                break;
            }
            found.insert(0, comment);
            cur_line = comment.start_line as isize - 1;
            if !comment.is_line_comment {
                break;
            }
        }

        self.clean_plain(&found)
    }

    fn clean_plain(&self, comments: &[CommentSpan]) -> String {
        if comments.is_empty() {
            return String::new();
        }

        // A single `/** ... */` block comment containing XML tags parses through `xml_doc`.
        if comments.len() == 1 && !comments[0].is_line_comment {
            let raw = safe_slice(self.text, comments[0].start, comments[0].end);
            if raw.starts_with("/**") && (raw.contains("<summary") || raw.contains("<inheritdoc")) {
                let inner = strip_block_comment_delims(raw);
                let unstarred: String = inner
                    .split('\n')
                    .map(|l| strip_starred_line(l).trim_end())
                    .collect::<Vec<_>>()
                    .join("\n");
                return xml_doc::parse_xml_doc(&unstarred, self.comment_skip);
            }
        }

        let mut lines = Vec::new();
        for &c in comments {
            let raw = safe_slice(self.text, c.start, c.end).replace('\t', "    ");
            if c.is_line_comment {
                let s = raw.trim_start_matches('/');
                let s = s.strip_prefix(' ').unwrap_or(s);
                lines.push(s.trim_end().to_string());
            } else {
                let inner = strip_block_comment_delims(&raw);
                for (idx, l) in inner.split('\n').enumerate() {
                    if idx == 0 {
                        lines.push(l.trim_start().trim_end().to_string());
                    } else {
                        lines.push(strip_starred_line(l).trim_end().to_string());
                    }
                }
            }
        }

        let lines: Vec<String> = lines.into_iter().filter(|l| !self.should_skip(l)).collect();

        if !lines.iter().any(|l| l.chars().any(char::is_alphanumeric)) {
            return String::new();
        }

        let min_indent = lines
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);

        lines
            .into_iter()
            .map(|l| {
                if l.trim().is_empty() {
                    String::new()
                } else {
                    l[min_indent.min(l.len())..].to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim_matches('\n')
            .to_string()
    }

    fn should_skip(&self, line: &str) -> bool {
        let trimmed = line.trim_start();
        self.comment_skip
            .iter()
            .any(|p| !p.is_empty() && trimmed.starts_with(p.as_str()))
    }
}

fn is_blank(text: &str, from: usize, to: usize) -> bool {
    safe_slice(text, from, to).trim().is_empty()
}

fn strip_block_comment_delims(raw: &str) -> &str {
    let s = raw.strip_prefix("/*").unwrap_or(raw);
    let s = s.trim_start_matches('*');
    let s = s.strip_suffix('/').unwrap_or(s);
    s.trim_end_matches('*')
}

// ---------------------------------------------------------------------------
// Attributes: `[Obsolete]` and `[audience.macros]` (Rule 7)
// ---------------------------------------------------------------------------

fn detect_file_audience<'a>(source: &str, root: Node<'_>, config: &'a Config) -> Option<&'a str> {
    if config.audience.file_macros.is_empty() {
        return None;
    }
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        if child.kind() != "global_attribute" {
            continue;
        }
        let mut ac = child.walk();
        for attr in child.named_children(&mut ac) {
            if attr.kind() != "attribute" {
                continue;
            }
            let Some(name_node) = attr.child_by_field_name("name") else {
                continue;
            };
            let raw_name = collapse_whitespace(safe_slice(
                source,
                name_node.start_byte(),
                name_node.end_byte(),
            ));
            if let Some(level) = match_audience_map(&raw_name, config, &config.audience.file_macros)
            {
                return Some(level);
            }
        }
    }
    None
}

fn extract_attributes(ctx: &CsContext<'_>, node: Node<'_>) -> AttrMeta {
    let mut meta = AttrMeta::default();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() != "attribute_list" {
            continue;
        }
        let mut ac = child.walk();
        for attr in child.named_children(&mut ac) {
            if attr.kind() != "attribute" {
                continue;
            }
            let Some(name_node) = attr.child_by_field_name("name") else {
                continue;
            };
            let raw_name = collapse_whitespace(ctx.node_text(name_node));
            let (short_name, base_name) = attribute_name_variants(&raw_name);

            if base_name == "Obsolete" && meta.deprecated.is_none() {
                let msg = extract_obsolete_message(ctx, attr).unwrap_or_default();
                meta.deprecated = Some(msg);
            }

            if meta.audience.is_none() {
                if let Some(level) =
                    match_audience_map(&raw_name, ctx.config, &ctx.config.audience.macros)
                {
                    meta.audience = Some(level.to_string());
                } else {
                    let _ = (short_name, base_name);
                }
            }
        }
    }
    meta
}

fn attribute_name_variants(raw_name: &str) -> (&str, &str) {
    let after_alias = raw_name.rsplit("::").next().unwrap_or(raw_name);
    let short = after_alias.rsplit('.').next().unwrap_or(after_alias).trim();
    let base = short.strip_suffix("Attribute").unwrap_or(short);
    (short, base)
}

fn match_audience_map<'a>(
    raw_name: &str,
    config: &'a Config,
    map: &std::collections::BTreeMap<String, Vec<String>>,
) -> Option<&'a str> {
    if map.is_empty() {
        return None;
    }
    let (short, base) = attribute_name_variants(raw_name);
    for level in &config.audience.levels {
        if let Some(patterns) = map.get(level) {
            if patterns
                .iter()
                .any(|p| match_name(p, raw_name) || match_name(p, short) || match_name(p, base))
            {
                return Some(level.as_str());
            }
        }
    }
    None
}

fn extract_obsolete_message(ctx: &CsContext<'_>, attr: Node<'_>) -> Option<String> {
    let arg_list = find_named_child(attr, |c| c.kind() == "attribute_argument_list")?;
    let mut cursor = arg_list.walk();
    for arg in arg_list.named_children(&mut cursor) {
        if arg.kind() != "attribute_argument" {
            continue;
        }
        if let Some(lit) = find_string_literal(arg) {
            return Some(unescape_csharp_string(ctx.node_text(lit)));
        }
    }
    None
}

fn find_string_literal(node: Node<'_>) -> Option<Node<'_>> {
    if matches!(
        node.kind(),
        "string_literal" | "verbatim_string_literal" | "raw_string_literal"
    ) {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(found) = find_string_literal(child) {
            return Some(found);
        }
    }
    None
}

fn unescape_csharp_string(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix("@\"")
        .and_then(|s| s.strip_suffix('"'))
    {
        return inner.replace("\"\"", "\"");
    }
    if trimmed.starts_with("\"\"\"") {
        let quotes = trimmed.bytes().take_while(|&b| b == b'"').count();
        if trimmed.len() >= quotes * 2
            && trimmed[trimmed.len() - quotes..].bytes().all(|b| b == b'"')
        {
            return trimmed[quotes..trimmed.len() - quotes].trim().to_string();
        }
    }
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
                Some('0') => out.push('\0'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Access modifiers (Rule 2)
// ---------------------------------------------------------------------------

fn collect_modifiers<'a>(ctx: &CsContext<'a>, node: Node<'_>) -> Vec<&'a str> {
    let mut mods = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifier" {
            mods.push(ctx.node_text(child).trim());
        } else if !child.is_named() && child.kind() == "ref" {
            // `ref struct` has an unnamed `"ref"` keyword before `"struct"`.
            mods.push("ref");
        }
    }
    mods
}

fn resolve_access(mods: &[&str], container: ContainerKind) -> Access {
    let has = |m: &str| mods.contains(&m);
    if has("public") {
        return Access::Public;
    }
    if has("private") && has("protected") {
        return Access::Private;
    }
    if has("protected") && has("internal") {
        return Access::Protected;
    }
    if has("protected") {
        return Access::Protected;
    }
    if has("internal") {
        return Access::Internal;
    }
    if has("private") || has("file") {
        return Access::Private;
    }
    match container {
        ContainerKind::Namespace => Access::Internal,
        ContainerKind::Interface => Access::Public,
        ContainerKind::ClassOrStruct => Access::Private,
    }
}

// ---------------------------------------------------------------------------
// Signature slicing & dedenting (Rules 3 & 7)
// ---------------------------------------------------------------------------

fn first_non_attr_start(node: Node<'_>) -> usize {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(
            child.kind(),
            "attribute_list"
                | "comment"
                | "documentation_comment"
                | "preproc_if"
                | "preproc_else"
                | "preproc_endif"
                | "preproc_region"
                | "preproc_endregion"
                | "preproc_pragma"
                | "preproc_nullable"
                | "preproc_line"
                | "preproc_warning"
                | "preproc_error"
        ) {
            continue;
        }
        return child.start_byte();
    }
    node.start_byte()
}

fn collect_stripped_ranges_within(
    node: Node<'_>,
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    if node.end_byte() <= start || node.start_byte() >= end {
        return;
    }
    if matches!(
        node.kind(),
        "attribute_list" | "comment" | "documentation_comment"
    ) {
        out.push((node.start_byte().max(start), node.end_byte().min(end)));
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_stripped_ranges_within(child, start, end, out);
    }
}

/// Extracts `text[start..end]` with any nested `attribute_list` or comment spans stripped and
/// multi-line indentation cleanly dedented relative to the declaration's starting column.
fn clean_signature_slice(ctx: &CsContext<'_>, node: Node<'_>, start: usize, end: usize) -> String {
    let mut ranges = Vec::new();
    collect_stripped_ranges_within(node, start, end, &mut ranges);
    ranges.sort_by_key(|&(s, _)| s);

    let mut raw = String::new();
    let mut cur = start;
    for (rs, re) in ranges {
        if rs > cur {
            let chunk = ctx.slice(cur, rs);
            // If the stripped span ends at a newline (e.g. `documentation_comment`) and sits on
            // its own line, drop the indentation preceding it so the next line does not double-indent.
            if ctx.slice(rs, re).ends_with('\n') {
                let without_indent = chunk.trim_end_matches([' ', '\t']);
                if without_indent.is_empty() || without_indent.ends_with('\n') {
                    raw.push_str(without_indent);
                } else {
                    raw.push_str(chunk);
                }
            } else {
                raw.push_str(chunk);
            }
        }
        cur = re.max(cur);
        // Drop a single separating space immediately after a stripped inline attribute.
        if cur < end
            && ctx.text.as_bytes().get(cur) == Some(&b' ')
            && !ctx.slice(rs, re).ends_with('\n')
        {
            cur += 1;
        }
    }
    if cur < end {
        raw.push_str(ctx.slice(cur, end));
    }

    let base_indent = ctx.comments.column_spaces(start);
    dedent_multiline(&raw, base_indent)
}

fn dedent_multiline(raw: &str, base_indent: usize) -> String {
    let trimmed = raw.trim();
    if !trimmed.contains('\n') {
        return trimmed.to_string();
    }
    let mut out_lines = Vec::new();
    for (idx, line) in trimmed.split('\n').enumerate() {
        let expanded = line.replace('\t', "    ");
        let clean = expanded.trim_end();
        if idx == 0 {
            out_lines.push(clean.trim_start().to_string());
        } else if clean.trim().is_empty() {
            // Skip blank lines left behind by stripped inline comments or attributes.
            continue;
        } else {
            let leading = clean.len() - clean.trim_start().len();
            let drop = leading.min(base_indent);
            out_lines.push(clean[drop..].to_string());
        }
    }
    out_lines.join("\n")
}

// ---------------------------------------------------------------------------
// AST walker: namespaces, types, members
// ---------------------------------------------------------------------------

fn walk_container(ctx: &mut CsContext<'_>, node: Node<'_>, current_ns: &str) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "namespace_declaration" => {
                let ns_raw = child
                    .child_by_field_name("name")
                    .map(|n| normalize_namespace_name(ctx.node_text(n)))
                    .unwrap_or_default();
                let next_ns = qualify(current_ns, &ns_raw);
                if !ns_raw.is_empty() && !ctx.is_excluded_namespace(&next_ns) {
                    if let Some(body) = child.child_by_field_name("body") {
                        walk_container(ctx, body, &next_ns);
                    }
                }
            }
            "file_scoped_namespace_declaration" => {
                let ns_raw = child
                    .child_by_field_name("name")
                    .map(|n| normalize_namespace_name(ctx.node_text(n)))
                    .unwrap_or_default();
                let next_ns = qualify(current_ns, &ns_raw);
                if !ns_raw.is_empty() && !ctx.is_excluded_namespace(&next_ns) {
                    walk_container(ctx, child, &next_ns);
                }
            }
            "class_declaration"
            | "struct_declaration"
            | "record_declaration"
            | "interface_declaration"
            | "enum_declaration" => {
                let aud = ctx.file_audience.to_string();
                parse_type(ctx, child, current_ns, "", ContainerKind::Namespace, &aud);
            }
            "delegate_declaration" => {
                let aud = ctx.file_audience.to_string();
                parse_delegate(ctx, child, current_ns, "", ContainerKind::Namespace, &aud);
            }
            _ => {}
        }
    }
}

fn parse_type(
    ctx: &mut CsContext<'_>,
    node: Node<'_>,
    scope: &str,
    enclosing_type: &str,
    container: ContainerKind,
    inherited_audience: &str,
) {
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        // Rule 2: A type inside a type that is left out is left out too.
        return;
    }

    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    let raw_name = ctx.node_text(name_node).trim();
    if raw_name.is_empty() {
        return;
    }

    let template_parameters = extract_type_parameters(ctx, node);
    // Rule 3: a generic type has its arity (`List`1`).
    let name = if template_parameters.is_empty() {
        raw_name.to_string()
    } else {
        format!("{raw_name}`{}", template_parameters.len())
    };
    let qname = qualify(scope, &name);

    let (kind, kind_label) = match node.kind() {
        "class_declaration" => (SymbolKind::Class, None),
        "struct_declaration" => (SymbolKind::Struct, None),
        "interface_declaration" => (SymbolKind::Interface, None),
        "enum_declaration" => (SymbolKind::Enum, None),
        "record_declaration" => {
            let is_struct = has_unnamed_token_before_name(node, "struct");
            let k = if is_struct {
                SymbolKind::Struct
            } else {
                SymbolKind::Class
            };
            (k, Some("record".to_string()))
        }
        _ => return,
    };

    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), inherited_audience);
    let comment = ctx.comments.find(node.start_byte());
    let bases = if kind == SymbolKind::Enum {
        Vec::new()
    } else {
        extract_bases(ctx, node)
    };

    let sig_start = first_non_attr_start(node);
    let body_node = node.child_by_field_name("body");
    let sig_end = if let Some(b) = body_node {
        b.start_byte()
    } else {
        let end = node.end_byte();
        let trimmed = ctx.slice(sig_start, end).trim_end();
        if trimmed.ends_with(';') {
            sig_start + trimmed.len() - 1
        } else {
            end
        }
    };
    let signature = clean_signature_slice(ctx, node, sig_start, sig_end);

    let mut symbol = Symbol {
        id: qname.clone(),
        kind,
        kind_label,
        name,
        qualified_name: qname.clone(),
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment,
        audience: audience.clone(),
        access,
        is_definition: true,
        enclosing_type: enclosing_type.to_string(),
        template_parameters,
        parameters: Vec::new(),
        return_type: None,
        bases,
        deprecated: attrs.deprecated,
        members: Vec::new(),
    };

    // Rule 1: The parameters of a primary constructor of a record are properties.
    let explicit_member_names = body_node
        .map(|b| collect_explicit_member_names(ctx, b))
        .unwrap_or_default();
    if node.kind() == "record_declaration" {
        if let Some(plist) = find_named_child(node, |c| c.kind() == "parameter_list") {
            let is_mutable_struct = kind == SymbolKind::Struct && !mods.contains(&"readonly");
            extract_record_primary_ctor_properties(
                ctx,
                plist,
                &mut symbol,
                is_mutable_struct,
                &explicit_member_names,
            );
        }
    }

    if let Some(body) = body_node {
        if kind == SymbolKind::Enum {
            parse_enumerators(ctx, body, &mut symbol);
        } else {
            let inner_container = if kind == SymbolKind::Interface {
                ContainerKind::Interface
            } else {
                ContainerKind::ClassOrStruct
            };
            parse_type_members(ctx, body, &mut symbol, inner_container);
        }
    }

    ctx.symbols.push(symbol);
}

fn parse_delegate(
    ctx: &mut CsContext<'_>,
    node: Node<'_>,
    scope: &str,
    enclosing_type: &str,
    container: ContainerKind,
    inherited_audience: &str,
) {
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return;
    }

    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    let raw_name = ctx.node_text(name_node).trim();
    if raw_name.is_empty() {
        return;
    }

    let template_parameters = extract_type_parameters(ctx, node);
    let name = if template_parameters.is_empty() {
        raw_name.to_string()
    } else {
        format!("{raw_name}`{}", template_parameters.len())
    };
    let qname = qualify(scope, &name);

    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), inherited_audience);
    let comment = ctx.comments.find(node.start_byte());
    let parameters = node
        .child_by_field_name("parameters")
        .map(|p| extract_parameters(ctx, p))
        .unwrap_or_default();
    let return_type = node
        .child_by_field_name("type")
        .map(|t| normalize_type_spacing(ctx.node_text(t)));

    let sig_start = first_non_attr_start(node);
    let signature = clean_signature_slice(ctx, node, sig_start, node.end_byte());

    ctx.symbols.push(Symbol {
        id: qname.clone(),
        kind: SymbolKind::Alias,
        kind_label: Some("delegate".to_string()),
        name,
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment,
        audience,
        access,
        is_definition: true,
        enclosing_type: enclosing_type.to_string(),
        template_parameters,
        parameters,
        return_type,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    });
}

fn has_unnamed_token_before_name(node: Node<'_>, token: &str) -> bool {
    let name_start = node
        .child_by_field_name("name")
        .map(|n| n.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.start_byte() >= name_start {
            break;
        }
        if !child.is_named() && child.kind() == token {
            return true;
        }
    }
    false
}

fn extract_type_parameters(ctx: &CsContext<'_>, node: Node<'_>) -> Vec<String> {
    let Some(list) = node
        .child_by_field_name("type_parameters")
        .or_else(|| find_named_child(node, |c| c.kind() == "type_parameter_list"))
    else {
        return Vec::new();
    };
    let mut params = Vec::new();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor) {
        if child.kind() != "type_parameter" {
            continue;
        }
        let start = first_non_attr_start(child);
        let text = collapse_whitespace(ctx.slice(start, child.end_byte()));
        if !text.is_empty() {
            params.push(text);
        }
    }
    params
}

fn extract_bases(ctx: &CsContext<'_>, node: Node<'_>) -> Vec<String> {
    let Some(list) = find_named_child(node, |c| c.kind() == "base_list") else {
        return Vec::new();
    };
    let mut bases = Vec::new();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor) {
        match child.kind() {
            "argument_list" | "comment" | "documentation_comment" => continue,
            "primary_constructor_base_type" => {
                if let Some(ty) = child.child_by_field_name("type") {
                    let s = normalize_type_spacing(ctx.node_text(ty));
                    if !s.is_empty() {
                        bases.push(s);
                    }
                }
            }
            _ => {
                let s = normalize_type_spacing(ctx.node_text(child));
                if !s.is_empty() {
                    bases.push(s);
                }
            }
        }
    }
    bases
}

fn collect_explicit_member_names(ctx: &CsContext<'_>, body: Node<'_>) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        match child.kind() {
            "property_declaration" | "event_declaration" => {
                if let Some(n) = child.child_by_field_name("name") {
                    names.insert(ctx.node_text(n).trim().to_string());
                }
            }
            "field_declaration" | "event_field_declaration" => {
                if let Some(vdecl) = find_named_child(child, |c| c.kind() == "variable_declaration")
                {
                    let mut vc = vdecl.walk();
                    for d in vdecl.named_children(&mut vc) {
                        if d.kind() == "variable_declarator" {
                            if let Some(n) = d.child_by_field_name("name") {
                                names.insert(ctx.node_text(n).trim().to_string());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    names
}

fn extract_record_primary_ctor_properties(
    ctx: &CsContext<'_>,
    param_list: Node<'_>,
    parent: &mut Symbol,
    is_mutable_struct: bool,
    explicit_member_names: &HashSet<String>,
) {
    if !ctx.is_access_allowed(Access::Public) {
        return;
    }
    let mut cursor = param_list.walk();
    for child in param_list.named_children(&mut cursor) {
        if child.kind() != "parameter" {
            continue;
        }
        let Some(name_node) = child.child_by_field_name("name") else {
            continue;
        };
        let Some(type_node) = child.child_by_field_name("type") else {
            continue;
        };
        let pname = ctx.node_text(name_node).trim();
        if pname.is_empty() || explicit_member_names.contains(pname) {
            continue;
        }
        let ptype = normalize_type_spacing(ctx.node_text(type_node));
        if ptype.is_empty() {
            continue;
        }
        let attrs = extract_attributes(ctx, child);
        let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);
        let accessors = if is_mutable_struct {
            "{ get; set; }"
        } else {
            "{ get; init; }"
        };
        let signature = format!("public {ptype} {pname} {accessors}");
        let qname = qualify(&parent.qualified_name, pname);
        parent.members.push(Symbol {
            id: qname.clone(),
            kind: SymbolKind::Property,
            kind_label: None,
            name: pname.to_string(),
            qualified_name: qname,
            language: "csharp".to_string(),
            module: ctx.module.to_string(),
            header: ctx.header.to_string(),
            source: ctx.location(child.start_byte()),
            signature,
            comment: ctx.comments.find(child.start_byte()),
            audience,
            access: Access::Public,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: Some(ptype),
            bases: Vec::new(),
            deprecated: attrs.deprecated,
            members: Vec::new(),
        });
    }
}

fn parse_enumerators(ctx: &CsContext<'_>, body: Node<'_>, enum_symbol: &mut Symbol) {
    if !ctx.is_access_allowed(Access::Public) {
        return;
    }
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        if child.kind() != "enum_member_declaration" {
            continue;
        }
        let Some(name_node) = child.child_by_field_name("name") else {
            continue;
        };
        let name = ctx.node_text(name_node).trim();
        if name.is_empty() {
            continue;
        }
        let attrs = extract_attributes(ctx, child);
        let audience = ctx.resolve_audience(attrs.audience.as_deref(), &enum_symbol.audience);
        let sig_start = first_non_attr_start(child);
        let signature = clean_signature_slice(ctx, child, sig_start, child.end_byte());
        let qname = qualify(&enum_symbol.qualified_name, name);
        enum_symbol.members.push(Symbol {
            id: qname.clone(),
            kind: SymbolKind::Enumerator,
            kind_label: None,
            name: name.to_string(),
            qualified_name: qname,
            language: "csharp".to_string(),
            module: ctx.module.to_string(),
            header: ctx.header.to_string(),
            source: ctx.location(child.start_byte()),
            signature,
            comment: ctx.comments.find(child.start_byte()),
            audience,
            access: Access::Public,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: None,
            bases: Vec::new(),
            deprecated: attrs.deprecated,
            members: Vec::new(),
        });
    }
}

fn parse_type_members(
    ctx: &mut CsContext<'_>,
    body: Node<'_>,
    parent: &mut Symbol,
    container: ContainerKind,
) {
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        match child.kind() {
            "class_declaration"
            | "struct_declaration"
            | "record_declaration"
            | "interface_declaration"
            | "enum_declaration" => {
                parse_type(
                    ctx,
                    child,
                    &parent.qualified_name,
                    &parent.qualified_name,
                    container,
                    &parent.audience,
                );
            }
            "delegate_declaration" => {
                parse_delegate(
                    ctx,
                    child,
                    &parent.qualified_name,
                    &parent.qualified_name,
                    container,
                    &parent.audience,
                );
            }
            "destructor_declaration" => {
                // Rule 1: A finaliser is left out.
            }
            "method_declaration" => {
                if let Some(m) = parse_method(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            "constructor_declaration" => {
                if let Some(m) = parse_constructor(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            "property_declaration" => {
                if let Some(m) = parse_property(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            "indexer_declaration" => {
                if let Some(m) = parse_indexer(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            "event_declaration" => {
                if let Some(m) = parse_event(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            "event_field_declaration" => {
                parse_event_field(ctx, child, parent, container);
            }
            "field_declaration" => {
                parse_field(ctx, child, parent, container);
            }
            "operator_declaration" => {
                if let Some(m) = parse_operator(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            "conversion_operator_declaration" => {
                if let Some(m) = parse_conversion_operator(ctx, child, parent, container) {
                    parent.members.push(m);
                }
            }
            _ => {}
        }
    }
}

fn has_explicit_interface(node: Node<'_>) -> bool {
    has_named_child(node, |c| c.kind() == "explicit_interface_specifier")
}

fn parse_method(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    if has_explicit_interface(node) {
        return None;
    }
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let name_node = node.child_by_field_name("name")?;
    let name = ctx.node_text(name_node).trim();
    if name.is_empty() {
        return None;
    }

    let template_parameters = extract_type_parameters(ctx, node);
    let parameters = node
        .child_by_field_name("parameters")
        .map(|p| extract_parameters(ctx, p))
        .unwrap_or_default();
    let return_type = node
        .child_by_field_name("returns")
        .map(|r| normalize_type_spacing(ctx.node_text(r)));

    let sig_start = first_non_attr_start(node);
    let body = node.child_by_field_name("body");
    let sig_end = body
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let mut signature = clean_signature_slice(ctx, node, sig_start, sig_end);
    if !signature.ends_with(';') {
        signature.push(';');
    }

    let qname = qualify(&parent.qualified_name, name);
    let param_types: Vec<&str> = parameters.iter().map(|p| p.ty.as_str()).collect();
    let id = format!("{qname}({})", param_types.join(", "));
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id,
        kind: SymbolKind::Method,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters,
        parameters,
        return_type,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

fn parse_constructor(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let name_node = node.child_by_field_name("name")?;
    let name = ctx.node_text(name_node).trim();
    if name.is_empty() {
        return None;
    }

    let param_node = node.child_by_field_name("parameters");
    let parameters = param_node
        .map(|p| extract_parameters(ctx, p))
        .unwrap_or_default();

    let sig_start = first_non_attr_start(node);
    let sig_end = find_named_child(node, |c| c.kind() == "constructor_initializer")
        .or_else(|| node.child_by_field_name("body"))
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let mut signature = clean_signature_slice(ctx, node, sig_start, sig_end);
    if !signature.ends_with(';') {
        signature.push(';');
    }

    let qname = qualify(&parent.qualified_name, name);
    let param_types: Vec<&str> = parameters.iter().map(|p| p.ty.as_str()).collect();
    let id = format!("{qname}({})", param_types.join(", "));
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id,
        kind: SymbolKind::Method,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters,
        return_type: None,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

fn format_accessor_list(ctx: &CsContext<'_>, accessors_node: Option<Node<'_>>) -> String {
    let Some(list) = accessors_node else {
        return "{ get; }".to_string();
    };
    let mut parts = Vec::new();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor) {
        if child.kind() != "accessor_declaration" {
            continue;
        }
        let mods = collect_modifiers(ctx, child);
        let Some(name_node) = child.child_by_field_name("name") else {
            continue;
        };
        let aname = ctx.node_text(name_node).trim();
        if aname.is_empty() {
            continue;
        }
        if mods.is_empty() {
            parts.push(format!("{aname};"));
        } else {
            parts.push(format!("{} {aname};", mods.join(" ")));
        }
    }
    if parts.is_empty() {
        "{ get; }".to_string()
    } else {
        format!("{{ {} }}", parts.join(" "))
    }
}

fn parse_property(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    if has_explicit_interface(node) {
        return None;
    }
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let name_node = node.child_by_field_name("name")?;
    let name = ctx.node_text(name_node).trim();
    if name.is_empty() {
        return None;
    }
    let return_type = node
        .child_by_field_name("type")
        .map(|t| normalize_type_spacing(ctx.node_text(t)));

    let sig_start = first_non_attr_start(node);
    let head = clean_signature_slice(ctx, node, sig_start, name_node.end_byte());
    let accessors = format_accessor_list(ctx, node.child_by_field_name("accessors"));
    let signature = format!("{head} {accessors}");

    let qname = qualify(&parent.qualified_name, name);
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id: qname.clone(),
        kind: SymbolKind::Property,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters: Vec::new(),
        return_type,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

fn parse_indexer(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    if has_explicit_interface(node) {
        return None;
    }
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let param_node = node.child_by_field_name("parameters")?;
    let parameters = extract_parameters(ctx, param_node);
    let return_type = node
        .child_by_field_name("type")
        .map(|t| normalize_type_spacing(ctx.node_text(t)));

    let sig_start = first_non_attr_start(node);
    let head = clean_signature_slice(ctx, node, sig_start, param_node.end_byte());
    let accessors = format_accessor_list(ctx, node.child_by_field_name("accessors"));
    let signature = format!("{head} {accessors}");

    let qname = qualify(&parent.qualified_name, "this");
    let param_types: Vec<&str> = parameters.iter().map(|p| p.ty.as_str()).collect();
    let id = format!("{qname}[{}]", param_types.join(", "));
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id,
        kind: SymbolKind::Property,
        kind_label: None,
        name: "this".to_string(),
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters,
        return_type,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

fn parse_event(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    if has_explicit_interface(node) {
        return None;
    }
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let name_node = node.child_by_field_name("name")?;
    let name = ctx.node_text(name_node).trim();
    if name.is_empty() {
        return None;
    }
    let return_type = node
        .child_by_field_name("type")
        .map(|t| normalize_type_spacing(ctx.node_text(t)));

    let sig_start = first_non_attr_start(node);
    let head = clean_signature_slice(ctx, node, sig_start, name_node.end_byte());
    let signature = format!("{head};");

    let qname = qualify(&parent.qualified_name, name);
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id: qname.clone(),
        kind: SymbolKind::Event,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters: Vec::new(),
        return_type,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

fn parse_event_field(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &mut Symbol,
    container: ContainerKind,
) {
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return;
    }
    let Some(vdecl) = find_named_child(node, |c| c.kind() == "variable_declaration") else {
        return;
    };
    let Some(type_node) = vdecl.child_by_field_name("type") else {
        return;
    };
    let type_text = normalize_type_spacing(ctx.node_text(type_node));
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);
    let comment = ctx.comments.find(node.start_byte());
    let prefix = if mods.is_empty() {
        format!("event {type_text}")
    } else {
        format!("{} event {type_text}", mods.join(" "))
    };

    let mut vc = vdecl.walk();
    for declarator in vdecl.named_children(&mut vc) {
        if declarator.kind() != "variable_declarator" {
            continue;
        }
        let Some(name_node) = declarator.child_by_field_name("name") else {
            continue;
        };
        let name = ctx.node_text(name_node).trim();
        if name.is_empty() {
            continue;
        }
        let qname = qualify(&parent.qualified_name, name);
        parent.members.push(Symbol {
            id: qname.clone(),
            kind: SymbolKind::Event,
            kind_label: None,
            name: name.to_string(),
            qualified_name: qname,
            language: "csharp".to_string(),
            module: ctx.module.to_string(),
            header: ctx.header.to_string(),
            source: ctx.location(node.start_byte()),
            signature: format!("{prefix} {name};"),
            comment: comment.clone(),
            audience: audience.clone(),
            access,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: Some(type_text.clone()),
            bases: Vec::new(),
            deprecated: attrs.deprecated.clone(),
            members: Vec::new(),
        });
    }
}

fn parse_field(ctx: &CsContext<'_>, node: Node<'_>, parent: &mut Symbol, container: ContainerKind) {
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return;
    }
    let Some(vdecl) = find_named_child(node, |c| c.kind() == "variable_declaration") else {
        return;
    };
    let Some(type_node) = vdecl.child_by_field_name("type") else {
        return;
    };
    let type_text = normalize_type_spacing(ctx.node_text(type_node));
    let is_const = mods.contains(&"const");
    let kind = if is_const {
        SymbolKind::Constant
    } else {
        SymbolKind::Field
    };
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);
    let comment = ctx.comments.find(node.start_byte());
    let prefix = if mods.is_empty() {
        type_text.clone()
    } else {
        format!("{} {type_text}", mods.join(" "))
    };

    let mut vc = vdecl.walk();
    for declarator in vdecl.named_children(&mut vc) {
        if declarator.kind() != "variable_declarator" {
            continue;
        }
        let Some(name_node) = declarator.child_by_field_name("name") else {
            continue;
        };
        let name = ctx.node_text(name_node).trim();
        if name.is_empty() {
            continue;
        }

        let decl_text = ctx.node_text(declarator).trim();
        let has_complex_init = contains_node_kind(declarator, "lambda_expression")
            || contains_node_kind(declarator, "anonymous_method_expression")
            || contains_node_kind(declarator, "initializer_expression");
        let keep_init =
            !decl_text.contains('\n') && !has_complex_init && (is_const || decl_text.len() <= 80);
        let signature = if keep_init {
            format!("{prefix} {decl_text};")
        } else {
            format!("{prefix} {name};")
        };

        let qname = qualify(&parent.qualified_name, name);
        parent.members.push(Symbol {
            id: qname.clone(),
            kind,
            kind_label: None,
            name: name.to_string(),
            qualified_name: qname,
            language: "csharp".to_string(),
            module: ctx.module.to_string(),
            header: ctx.header.to_string(),
            source: ctx.location(node.start_byte()),
            signature,
            comment: comment.clone(),
            audience: audience.clone(),
            access,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: Some(type_text.clone()),
            bases: Vec::new(),
            deprecated: attrs.deprecated.clone(),
            members: Vec::new(),
        });
    }
}

fn parse_operator(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    if has_explicit_interface(node) {
        return None;
    }
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let op_node = node.child_by_field_name("operator")?;
    let op_text = ctx.node_text(op_node).trim();
    if op_text.is_empty() {
        return None;
    }

    let is_checked = has_unnamed_token(node, "checked");
    let name = if is_checked {
        format!("operator checked {op_text}")
    } else if op_text.starts_with(|c: char| c.is_ascii_alphabetic()) {
        format!("operator {op_text}")
    } else {
        format!("operator{op_text}")
    };

    let parameters = node
        .child_by_field_name("parameters")
        .map(|p| extract_parameters(ctx, p))
        .unwrap_or_default();
    let return_type = node
        .child_by_field_name("type")
        .map(|t| normalize_type_spacing(ctx.node_text(t)));

    let sig_start = first_non_attr_start(node);
    let sig_end = node
        .child_by_field_name("body")
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let mut signature = clean_signature_slice(ctx, node, sig_start, sig_end);
    if !signature.ends_with(';') {
        signature.push(';');
    }

    let qname = qualify(&parent.qualified_name, &name);
    let param_types: Vec<&str> = parameters.iter().map(|p| p.ty.as_str()).collect();
    let id = format!("{qname}({})", param_types.join(", "));
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id,
        kind: SymbolKind::Method,
        kind_label: None,
        name,
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters,
        return_type,
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

fn parse_conversion_operator(
    ctx: &CsContext<'_>,
    node: Node<'_>,
    parent: &Symbol,
    container: ContainerKind,
) -> Option<Symbol> {
    if has_explicit_interface(node) {
        return None;
    }
    let mods = collect_modifiers(ctx, node);
    let access = resolve_access(&mods, container);
    if !ctx.is_access_allowed(access) {
        return None;
    }

    let type_node = node.child_by_field_name("type")?;
    let target_type = normalize_type_spacing(ctx.node_text(type_node));
    if target_type.is_empty() {
        return None;
    }

    let is_checked = has_unnamed_token(node, "checked");
    let name = if is_checked {
        format!("operator checked {target_type}")
    } else {
        format!("operator {target_type}")
    };

    let parameters = node
        .child_by_field_name("parameters")
        .map(|p| extract_parameters(ctx, p))
        .unwrap_or_default();

    let sig_start = first_non_attr_start(node);
    let sig_end = node
        .child_by_field_name("body")
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let mut signature = clean_signature_slice(ctx, node, sig_start, sig_end);
    if !signature.ends_with(';') {
        signature.push(';');
    }

    let qname = qualify(&parent.qualified_name, &name);
    let param_types: Vec<&str> = parameters.iter().map(|p| p.ty.as_str()).collect();
    let id = format!("{qname}({})", param_types.join(", "));
    let attrs = extract_attributes(ctx, node);
    let audience = ctx.resolve_audience(attrs.audience.as_deref(), &parent.audience);

    Some(Symbol {
        id,
        kind: SymbolKind::Method,
        kind_label: None,
        name,
        qualified_name: qname,
        language: "csharp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature,
        comment: ctx.comments.find(node.start_byte()),
        audience,
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters,
        return_type: Some(target_type),
        bases: Vec::new(),
        deprecated: attrs.deprecated,
        members: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Parameters (Rule 4)
// ---------------------------------------------------------------------------

fn extract_parameters(ctx: &CsContext<'_>, list: Node<'_>) -> Vec<Parameter> {
    let mut result = Vec::new();
    let mut cursor = list.walk();
    let mut in_params = false;
    let mut params_type: Option<String> = None;

    if !cursor.goto_first_child() {
        return result;
    }

    loop {
        let child = cursor.node();
        let field = cursor.field_name();

        if child.kind() == "parameter" {
            in_params = false;
            params_type = None;
            if let Some(p) = parse_parameter(ctx, child) {
                result.push(p);
            }
        } else if !child.is_named() && child.kind() == "params" {
            // `_parameter_array` is inlined into `parameter_list` / `bracketed_parameter_list`.
            in_params = true;
            params_type = None;
        } else if in_params && child.is_named() {
            if field == Some("type") {
                params_type = Some(normalize_type_spacing(ctx.node_text(child)));
            } else if field == Some("name") {
                let pname = ctx.node_text(child).trim().to_string();
                let ty = match params_type.take() {
                    Some(t) if !t.is_empty() => format!("params {t}"),
                    _ => "params _".to_string(),
                };
                result.push(Parameter {
                    name: pname,
                    ty,
                    default: None,
                });
                in_params = false;
            }
        }

        if !cursor.goto_next_sibling() {
            break;
        }
    }

    result
}

fn parse_parameter(ctx: &CsContext<'_>, node: Node<'_>) -> Option<Parameter> {
    let type_node = node.child_by_field_name("type")?;
    let name_node = node.child_by_field_name("name");

    let mut kept_mods = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.start_byte() >= type_node.start_byte() {
            break;
        }
        if child.kind() == "modifier" {
            let m = ctx.node_text(child).trim();
            // Rule 4: keep `ref`, `out`, `in`, `params`; drop `this`, `scoped`, `readonly`.
            if matches!(m, "ref" | "out" | "in" | "params") {
                kept_mods.push(m);
            }
        }
    }

    let base_ty = normalize_type_spacing(ctx.node_text(type_node));
    if base_ty.is_empty() {
        return None;
    }
    let ty = if kept_mods.is_empty() {
        base_ty
    } else {
        format!("{} {base_ty}", kept_mods.join(" "))
    };

    let name = name_node
        .map(|n| ctx.node_text(n).trim().to_string())
        .unwrap_or_default();

    // Default value sits after `=` following `name` (if present).
    let default = extract_parameter_default(ctx, node, name_node.unwrap_or(type_node));

    Some(Parameter { name, ty, default })
}

fn extract_parameter_default(
    ctx: &CsContext<'_>,
    param: Node<'_>,
    after_node: Node<'_>,
) -> Option<String> {
    let tail = ctx.slice(after_node.end_byte(), param.end_byte());
    let eq_pos = tail.find('=')?;
    let val = collapse_whitespace(&tail[eq_pos + 1..]);
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

fn has_unnamed_token(node: Node<'_>, token: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.kind() == token {
            return true;
        }
    }
    false
}

fn contains_node_kind(node: Node<'_>, kind: &str) -> bool {
    if node.kind() == kind {
        return true;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if contains_node_kind(child, kind) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_str(code: &str, config: &Config) -> ExtractResult {
        let mut ext = CsharpExtractor::new().unwrap();
        let ctx = FileContext {
            text: code,
            file_path: "src/Test.cs",
            header: "Test.cs",
            module: "App",
            default_audience: &config.audience.default,
            forced_audience: None,
            config,
        };
        ext.extract(&ctx).unwrap()
    }

    #[test]
    fn extracts_params_ref_out_in_and_strips_this_and_attrs() {
        let code = r#"
namespace App;
public static class Ops
{
    public static void Run([NotNull] this string s, ref int a, out string b, in double c, [Attr] params object[] args) {}
}
"#;
        let cfg = Config::default();
        let res = extract_str(code, &cfg);
        assert_eq!(res.symbols.len(), 1);
        let m = &res.symbols[0].members[0];
        assert_eq!(
            m.id,
            "App.Ops.Run(string, ref int, out string, in double, params object[])"
        );
        assert!(!m.signature.contains("[NotNull]"));
        assert!(!m.signature.contains("[Attr]"));
        assert!(m.signature.contains("this string s"));
    }

    #[test]
    fn reads_both_balanced_and_split_preproc_branches() {
        let balanced = r#"
namespace App;
public class Cond
{
#if WINDOWS
    public void WinOnly() {}
#elif LINUX
    public void LinuxOnly() {}
#else
    public void OtherOnly() {}
#endif
}
"#;
        let cfg = Config::default();
        let res = extract_str(balanced, &cfg);
        let names: Vec<&str> = res.symbols[0]
            .members
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(names, ["WinOnly", "LinuxOnly", "OtherOnly"]);

        let split = r#"
namespace App;
#if NET8
public class Split : IBaseA
#else
public class Split : IBaseB
#endif
{
    public void Go() {}
}
"#;
        let res2 = extract_str(split, &cfg);
        let bases: Vec<&str> = res2
            .symbols
            .iter()
            .flat_map(|s| s.bases.iter().map(String::as_str))
            .collect();
        assert_eq!(bases, ["IBaseA", "IBaseB"]);
    }

    #[test]
    fn damaged_input_does_not_panic() {
        let cfg = Config::default();
        for bad in [
            "public class {{{ broken",
            "/// <summary>unclosed\nnamespace A.\npublic record (int x = ;;;",
            "#if A\npublic class X {\n#else\n}}}}\n#endif",
            "using ; [Obsolete(\"unterminated",
            "\u{feff}\r\npublic interface I<T,> : where T : { void M(params ); }",
        ] {
            let _ = extract_str(bad, &cfg);
        }
    }
}
