//! Tree-sitter C++ header extractor.
//! Rules: docs/design/symbol-index.md ("C++ rules", "Stable id", "Structure", "Audience").

use std::collections::BTreeMap;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

use crate::config::Config;
use crate::extract::cpp_comments::DocComments;
use crate::extract::cpp_preprocess::{
    detect_declaration_audience, detect_deprecation, detect_file_audience, expand_local_macros,
    is_undefed, normalize_source, sanitize_for_parse, strip_macros_from_signature, MacroRules,
};
use crate::extract::pattern::{match_name, match_name_icase};
use crate::extract::text::{
    access_name, collapse_whitespace, find_named_child, has_named_child, normalize_type_spacing,
};
use crate::extract::{ExtractResult, FileContext, RawImport};
use crate::symbols::{Access, Diagnostic, Parameter, SourceLocation, Symbol, SymbolKind};

const COMMENT_QUERY: &str = "(comment) @comment";
const INCLUDE_QUERY: &str = "(preproc_include path: (_) @path)";

/// Reusable C++ parser and compiled tree-sitter queries.
pub struct CppExtractor {
    parser: Parser,
    comment_query: Query,
    include_query: Query,
}

impl CppExtractor {
    pub fn new() -> Result<Self, String> {
        let language: Language = tree_sitter_cpp::LANGUAGE.into();
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|e| format!("cpp parser init: {e}"))?;
        let comment_query =
            Query::new(&language, COMMENT_QUERY).map_err(|e| format!("cpp comment query: {e}"))?;
        let include_query =
            Query::new(&language, INCLUDE_QUERY).map_err(|e| format!("cpp include query: {e}"))?;
        Ok(Self {
            parser,
            comment_query,
            include_query,
        })
    }

    /// Extracts unmerged symbols and raw `#include` imports from one C++ header.
    pub fn extract(&mut self, file: &FileContext<'_>) -> Result<ExtractResult, String> {
        let normalized = normalize_source(file.text);
        if normalized.trim().is_empty() {
            return Ok(ExtractResult::default());
        }

        let rules = MacroRules::new(&file.config.cpp, &file.config.audience);
        let file_macro_audience = detect_file_audience(&normalized, &rules);
        let file_audience = file
            .forced_audience
            .or(file_macro_audience)
            .unwrap_or(file.default_audience);

        let expanded = expand_local_macros(&normalized);
        let sanitized = sanitize_for_parse(&expanded, &rules);

        let Some(tree) = self.parser.parse(&sanitized, None) else {
            return Err(format!("cpp parse failed: {}", file.file_path));
        };

        let root = tree.root_node();
        let imports = collect_imports(&sanitized, root, &self.include_query);
        let comments = DocComments::new(
            &expanded,
            &sanitized,
            root,
            &self.comment_query,
            &file.config.cpp.comment_skip,
        );

        let mut ctx = HeaderContext {
            text: &expanded,
            sanitized: &sanitized,
            comments: &comments,
            rules: &rules,
            config: file.config,
            file_path: file.file_path,
            header: file.header,
            module: file.module,
            file_audience,
            forced_audience: file.forced_audience,
            symbols: Vec::new(),
            function_groups: BTreeMap::new(),
            function_group_order: Vec::new(),
            diagnostics: Vec::new(),
        };

        walk_node(&mut ctx, root, None, None, &[], "");

        let HeaderContext {
            mut symbols,
            mut function_groups,
            function_group_order,
            mut diagnostics,
            ..
        } = ctx;
        diagnostics.sort_by_key(|d| d.line);
        diagnostics.dedup_by_key(|d| d.line);
        for qname in function_group_order {
            if let Some(group) = function_groups.remove(&qname) {
                symbols.push(group);
            }
        }

        Ok(ExtractResult {
            symbols,
            imports,
            diagnostics,
        })
    }
}

struct HeaderContext<'a> {
    text: &'a str,
    sanitized: &'a str,
    comments: &'a DocComments<'a>,
    rules: &'a MacroRules<'a>,
    config: &'a Config,
    file_path: &'a str,
    header: &'a str,
    module: &'a str,
    file_audience: &'a str,
    forced_audience: Option<&'a str>,
    symbols: Vec<Symbol>,
    function_groups: BTreeMap<String, Symbol>,
    function_group_order: Vec<String>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> HeaderContext<'a> {
    fn text_slice(&self, start: usize, end: usize) -> &'a str {
        let s = start.min(self.text.len());
        let e = end.max(s).min(self.text.len());
        &self.text[s..e]
    }

    fn node_text(&self, node: Node<'_>) -> &'a str {
        self.text_slice(node.start_byte(), node.end_byte())
    }

    fn sanitized_node_text(&self, node: Node<'_>) -> &'a str {
        let s = node.start_byte().min(self.sanitized.len());
        let e = node.end_byte().max(s).min(self.sanitized.len());
        &self.sanitized[s..e]
    }

    fn signature(&self, start: usize, end: usize) -> String {
        strip_macros_from_signature(self.text_slice(start, end), self.rules)
    }

    fn line_start_of(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let end = offset.min(self.text.len());
        match self.text[..end].rfind('\n') {
            Some(pos) => pos + 1,
            None => 0,
        }
    }

    /// Walks upward from `start`'s line across directly preceding lines that contain only
    /// stripped macros (e.g., `LIB_DEPRECATED_SINCE(...)` or `LIB_SDK` on its own line) or
    /// standalone C++ attributes (`[[deprecated("...")]]`), stopping at any blank line,
    /// comment, or other code.
    fn declaration_prefix_start(&self, start: usize) -> usize {
        let mut line_start = self.line_start_of(start);
        while line_start > 0 {
            let prev_end = line_start - 1; // index of '\n'
            let prev_start = self.line_start_of(prev_end);
            let raw_line = &self.text[prev_start..prev_end];
            let san_line = &self.sanitized[prev_start..prev_end];
            let raw_trim = raw_line.trim();
            if raw_trim.is_empty() || raw_trim.starts_with("//") || raw_trim.starts_with("/*") {
                break;
            }
            let san_trim = san_line.trim();
            let is_attr_line = san_trim.starts_with("[[") && san_trim.ends_with("]]");
            if san_trim.is_empty() || is_attr_line {
                line_start = prev_start;
            } else {
                break;
            }
        }
        line_start
    }

    fn resolve_audience(&self, start: usize, end: usize, inherited: &str) -> String {
        if let Some(forced) = self.forced_audience {
            return forced.to_string();
        }
        let prefix_start = self.declaration_prefix_start(start);
        let snippet = self.text_slice(prefix_start, end.max(prefix_start));
        if let Some(marked) = detect_declaration_audience(snippet, self.rules) {
            return marked.to_string();
        }
        inherited.to_string()
    }

    fn resolve_deprecation(&self, start: usize, end: usize) -> Option<String> {
        let prefix_start = self.declaration_prefix_start(start);
        let snippet = self.text_slice(prefix_start, end.max(prefix_start));
        detect_deprecation(snippet, self.rules)
    }

    fn audience_rank(&self, level: &str) -> usize {
        self.config
            .audience
            .levels
            .iter()
            .position(|l| l == level)
            .unwrap_or(usize::MAX)
    }

    fn most_public<'b>(&self, a: &'b str, b: &'b str) -> &'b str {
        if self.audience_rank(b) < self.audience_rank(a) {
            b
        } else {
            a
        }
    }

    fn is_access_allowed(&self, access: Access) -> bool {
        let name = access_name(access);
        self.config.cpp.access.iter().any(|a| a == name)
    }

    fn is_excluded_namespace(&self, ns_name: &str) -> bool {
        let patterns = &self.config.cpp.exclude_namespaces;
        if patterns.iter().any(|p| match_name_icase(p, ns_name)) {
            return true;
        }
        ns_name
            .split("::")
            .any(|seg| patterns.iter().any(|p| match_name_icase(p, seg.trim())))
    }

    fn is_public_macro(&self, name: &str) -> bool {
        let cpp = &self.config.cpp;
        let included = cpp.public_macros.iter().any(|p| match_name(p, name));
        if !included {
            return false;
        }
        let excluded = cpp.exclude_macros.iter().any(|p| match_name(p, name));
        if excluded {
            return false;
        }
        !is_undefed(self.text, name)
    }

    /// The number of symbols that are found up to now.
    fn found(&self) -> usize {
        let grouped: usize = self.function_groups.values().map(|g| g.members.len()).sum();
        self.symbols.len() + grouped
    }

    fn report(&mut self, declaration: Node<'_>, error: Node<'_>, read: bool) {
        let start = declaration.start_byte();
        let line_at = |text: &'a str| {
            let from = text[..start].rfind('\n').map_or(0, |at| at + 1);
            text[from..].lines().next().unwrap_or_default().trim()
        };
        let mut text: String = line_at(self.text).chars().take(160).collect();
        if text.is_empty() {
            text = collapse_whitespace(self.node_text(error));
        }
        let hint = unknown_macro(line_at(self.sanitized))
            .map(|name| {
                format!("unknown macro `{name}`? Add it to `[cpp] strip_macros` in docatlas.toml")
            })
            .unwrap_or_default();
        let reason = if read {
            "syntax error, the declaration can be read wrong"
        } else {
            "syntax error, the declaration is skipped"
        };
        let line = self.location(start).line;
        self.diagnostics.push(Diagnostic {
            file: self.file_path.to_string(),
            line,
            text,
            reason: reason.to_string(),
            hint,
        });
    }

    fn location(&self, start: usize) -> SourceLocation {
        SourceLocation {
            file: self.file_path.to_string(),
            line: self.comments.line_number(start),
        }
    }
}

fn collect_imports(sanitized: &str, root: Node<'_>, query: &Query) -> Vec<RawImport> {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, root, sanitized.as_bytes());
    let mut imports = Vec::new();
    while let Some(m) = matches.next() {
        for cap in m.captures() {
            let node = cap.node;
            let raw = &sanitized[node.start_byte()..node.end_byte()];
            let trimmed = raw.trim();
            if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                if !inner.is_empty() {
                    imports.push(RawImport {
                        target: inner.replace('\\', "/"),
                        is_system: false,
                    });
                }
            } else if let Some(inner) = trimmed.strip_prefix('<').and_then(|s| s.strip_suffix('>'))
            {
                if !inner.is_empty() {
                    imports.push(RawImport {
                        target: inner.replace('\\', "/"),
                        is_system: true,
                    });
                }
            }
        }
    }
    imports
}

fn is_type_specifier(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "class_specifier" | "struct_specifier" | "union_specifier" | "enum_specifier"
    )
}

fn is_conditional(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" | "preproc_elifdef"
    )
}

fn qualify(scope: &str, name: &str) -> String {
    if scope.is_empty() {
        name.to_string()
    } else {
        format!("{scope}::{name}")
    }
}

fn walk_node(
    ctx: &mut HeaderContext<'_>,
    node: Node<'_>,
    outer_start: Option<usize>,
    condition_start: Option<usize>,
    template_params: &[String],
    current_ns: &str,
) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let start = outer_start.unwrap_or_else(|| child.start_byte());
        // Types, namespaces and blocks report their own parts.
        let broken = if is_type_specifier(child) || is_container(child) {
            None
        } else {
            syntax_error(child)
        };
        let before = ctx.found();
        if is_conditional(child) {
            walk_node(
                ctx,
                child,
                None,
                condition_start.or_else(|| Some(child.start_byte())),
                &[],
                current_ns,
            );
            continue;
        }
        if is_type_specifier(child) {
            let aud = ctx.file_audience.to_string();
            parse_type(
                ctx,
                child,
                start,
                template_params,
                current_ns,
                "",
                Access::Public,
                &aud,
            );
            continue;
        }

        match child.kind() {
            "namespace_definition" => {
                let ns_raw = child
                    .child_by_field_name("name")
                    .map(|n| normalize_namespace_name(ctx.node_text(n)))
                    .unwrap_or_default();
                let body = child.child_by_field_name("body");
                if let Some(body_node) = body {
                    if !ns_raw.is_empty() && !ctx.is_excluded_namespace(&ns_raw) {
                        let next_ns = qualify(current_ns, &ns_raw);
                        walk_node(ctx, body_node, None, condition_start, &[], &next_ns);
                    }
                }
            }

            "declaration" | "function_definition" => {
                let aud = ctx.file_audience.to_string();
                let inner_type = find_named_child(child, |c| {
                    is_type_specifier(c) && c.child_by_field_name("body").is_some()
                });
                if let Some(inner) = inner_type {
                    parse_type(
                        ctx,
                        inner,
                        start,
                        template_params,
                        current_ns,
                        "",
                        Access::Public,
                        &aud,
                    );
                } else if child.kind() == "declaration"
                    && child.child_by_field_name("declarator").is_none()
                {
                    // Standalone forward declaration wrapped in a `declaration` node, e.g. `class Foo;`.
                    if let Some(fwd) = find_named_child(child, is_type_specifier) {
                        parse_type(
                            ctx,
                            fwd,
                            start,
                            template_params,
                            current_ns,
                            "",
                            Access::Public,
                            &aud,
                        );
                        continue;
                    }
                }

                if let Some(function) = parse_function(
                    ctx,
                    child,
                    start,
                    template_params,
                    SymbolKind::Function,
                    current_ns,
                    Access::Public,
                    &aud,
                ) {
                    add_to_function_group(ctx, function);
                } else if let Some(variable) = parse_variable(
                    ctx,
                    child,
                    start,
                    template_params,
                    inner_type,
                    false,
                    current_ns,
                    Access::Public,
                    &aud,
                ) {
                    ctx.symbols.push(variable);
                }
            }

            "alias_declaration" | "type_definition" | "using_declaration" => {
                let aud = ctx.file_audience.to_string();
                if let Some(alias) = parse_alias(
                    ctx,
                    child,
                    start,
                    template_params,
                    current_ns,
                    Access::Public,
                    &aud,
                ) {
                    ctx.symbols.push(alias);
                }
            }

            "concept_definition" => {
                if let Some(name_node) = child.child_by_field_name("name") {
                    let name = collapse_whitespace(ctx.node_text(name_node));
                    if !name.is_empty() {
                        let aud = ctx.file_audience.to_string();
                        let sym = create_symbol(
                            ctx,
                            SymbolKind::Concept,
                            &name,
                            current_ns,
                            child,
                            start,
                            child.end_byte(),
                            Access::Public,
                            &aud,
                            template_params.to_vec(),
                            None,
                            None,
                        );
                        ctx.symbols.push(sym);
                    }
                }
            }

            "preproc_def" | "preproc_function_def" => {
                if let Some(name_node) = child.child_by_field_name("name") {
                    let name = ctx.node_text(name_node).trim();
                    if !name.is_empty() && ctx.is_public_macro(name) {
                        let sym = parse_macro(ctx, child, name, condition_start);
                        ctx.symbols.push(sym);
                    }
                }
            }

            "template_declaration" => {
                let mut combined_params = template_params.to_vec();
                combined_params.extend(extract_template_parameters(ctx, child));
                walk_node(
                    ctx,
                    child,
                    Some(start),
                    condition_start,
                    &combined_params,
                    current_ns,
                );
            }

            "linkage_specification" => {
                let body = child.child_by_field_name("body");
                let is_block = body.is_some_and(|b| b.kind() == "declaration_list");
                if is_block {
                    walk_node(ctx, body.unwrap(), None, condition_start, &[], current_ns);
                } else {
                    walk_node(
                        ctx,
                        child,
                        Some(start),
                        condition_start,
                        template_params,
                        current_ns,
                    );
                }
            }

            _ => {}
        }
        if let Some(error) = broken {
            ctx.report(child, error, ctx.found() > before);
        }
    }
}

/// A node whose declarations are visited one by one.
fn is_container(node: Node<'_>) -> bool {
    is_conditional(node)
        || matches!(
            node.kind(),
            "namespace_definition" | "linkage_specification" | "template_declaration"
        )
}

/// The first place in a declaration that the parser did not understand. Function bodies do not
/// count: nothing is read from them.
fn syntax_error(node: Node<'_>) -> Option<Node<'_>> {
    if node.is_error() || node.is_missing() {
        return Some(node);
    }
    if !node.has_error() {
        return None;
    }
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
    children
        .into_iter()
        .filter(|c| {
            !matches!(
                c.kind(),
                "compound_statement" | "field_initializer_list" | "field_declaration_list"
            )
        })
        .find_map(syntax_error)
}

/// An identifier such as `LIB_INLINE` that is still there after the known macros are blanked.
fn unknown_macro(line: &str) -> Option<&str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|word| {
            word.len() >= 4
                && word.starts_with(|c: char| c.is_ascii_uppercase())
                && !word.chars().any(|c| c.is_ascii_lowercase())
        })
}

fn normalize_namespace_name(raw: &str) -> String {
    raw.split("::")
        .map(|seg| {
            let s = seg.trim();
            s.strip_prefix("inline")
                .filter(|r| r.starts_with(char::is_whitespace))
                .map(str::trim)
                .unwrap_or(s)
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("::")
}

fn extract_template_parameters(ctx: &HeaderContext<'_>, template_decl: Node<'_>) -> Vec<String> {
    let Some(param_list) = template_decl.child_by_field_name("parameters") else {
        return Vec::new();
    };
    let mut params = Vec::new();
    let mut cursor = param_list.walk();
    for child in param_list.named_children(&mut cursor) {
        if child.kind() == "comment" {
            continue;
        }
        let text = collapse_whitespace(ctx.sanitized_node_text(child));
        if !text.is_empty() {
            params.push(text);
        }
    }
    params
}

#[allow(clippy::too_many_arguments)]
fn create_symbol(
    ctx: &HeaderContext<'_>,
    kind: SymbolKind,
    name: &str,
    scope: &str,
    node: Node<'_>,
    start: usize,
    signature_end: usize,
    access: Access,
    default_audience: &str,
    template_parameters: Vec<String>,
    return_type: Option<String>,
    signature_override: Option<String>,
) -> Symbol {
    let qname = qualify(scope, name);
    Symbol {
        id: qname.clone(),
        kind,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qname,
        language: "cpp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(start),
        signature: signature_override.unwrap_or_else(|| ctx.signature(start, signature_end)),
        comment: ctx.comments.find(start, node.end_byte(), true),
        audience: ctx.resolve_audience(start, signature_end, default_audience),
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters,
        parameters: Vec::new(),
        return_type,
        bases: Vec::new(),
        deprecated: ctx.resolve_deprecation(start, signature_end),
        members: Vec::new(),
    }
}

fn add_to_function_group(ctx: &mut HeaderContext<'_>, function: Symbol) {
    let qname = function.qualified_name.clone();
    if ctx.function_groups.contains_key(&qname) {
        let best = {
            let group = &ctx.function_groups[&qname];
            ctx.most_public(&group.audience, &function.audience)
                .to_string()
        };
        let group = ctx.function_groups.get_mut(&qname).unwrap();
        group.audience = best;
        group.members.push(function);
    } else {
        let group = Symbol {
            id: qname.clone(),
            kind: SymbolKind::FunctionGroup,
            kind_label: None,
            name: function.name.clone(),
            qualified_name: qname.clone(),
            language: "cpp".to_string(),
            module: ctx.module.to_string(),
            header: ctx.header.to_string(),
            source: function.source.clone(),
            signature: function.signature.clone(),
            comment: String::new(),
            audience: function.audience.clone(),
            access: Access::Public,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: None,
            bases: Vec::new(),
            deprecated: None,
            members: vec![function],
        };
        ctx.function_group_order.push(qname.clone());
        ctx.function_groups.insert(qname, group);
    }
}

fn parse_macro(
    ctx: &HeaderContext<'_>,
    node: Node<'_>,
    name: &str,
    condition_start: Option<usize>,
) -> Symbol {
    let params = node
        .child_by_field_name("parameters")
        .map(|n| collapse_whitespace(ctx.node_text(n)))
        .unwrap_or_default();
    let mut comment = ctx.comments.find(node.start_byte(), node.end_byte(), true);
    if comment.is_empty() {
        if let Some(cstart) = condition_start {
            comment = ctx.comments.find(cstart, cstart, false);
        }
    }
    Symbol {
        id: name.to_string(),
        kind: SymbolKind::Macro,
        kind_label: None,
        name: name.to_string(),
        qualified_name: name.to_string(),
        language: "cpp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(node.start_byte()),
        signature: format!("#define {name}{params}"),
        comment,
        audience: ctx.file_audience.to_string(),
        access: Access::Public,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters: Vec::new(),
        return_type: None,
        bases: Vec::new(),
        deprecated: None,
        members: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_type(
    ctx: &mut HeaderContext<'_>,
    type_node: Node<'_>,
    start: usize,
    template_params: &[String],
    scope: &str,
    enclosing_type: &str,
    access: Access,
    default_audience: &str,
) {
    let Some(name_node) = type_node.child_by_field_name("name") else {
        return;
    };
    let name = collapse_whitespace(ctx.node_text(name_node));
    if name.is_empty() {
        return;
    }

    let body_node = type_node.child_by_field_name("body");
    let header_end = body_node
        .map(|b| b.start_byte())
        .unwrap_or_else(|| type_node.end_byte());
    let kind = match type_node.kind() {
        "class_specifier" => SymbolKind::Class,
        "union_specifier" => SymbolKind::Union,
        "enum_specifier" => SymbolKind::Enum,
        _ => SymbolKind::Struct,
    };

    let qname = qualify(scope, &name);
    let allow_trailing = !ctx.text_slice(start, type_node.end_byte()).contains('\n');
    let bases = extract_bases(ctx, type_node);

    let mut symbol = Symbol {
        id: qname.clone(),
        kind,
        kind_label: None,
        name,
        qualified_name: qname,
        language: "cpp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(start),
        signature: collapse_whitespace(&ctx.signature(start, header_end)),
        comment: ctx
            .comments
            .find(start, type_node.end_byte(), allow_trailing),
        audience: ctx.resolve_audience(start, header_end, default_audience),
        access,
        is_definition: body_node.is_some(),
        enclosing_type: enclosing_type.to_string(),
        template_parameters: template_params.to_vec(),
        parameters: Vec::new(),
        return_type: None,
        bases,
        deprecated: ctx.resolve_deprecation(start, header_end),
        members: Vec::new(),
    };

    if let Some(body) = body_node {
        if symbol.kind == SymbolKind::Enum {
            parse_enumerators(ctx, body, &mut symbol);
        } else {
            let mut current_access = if symbol.kind == SymbolKind::Class {
                Access::Private
            } else {
                Access::Public
            };
            parse_type_members(ctx, body, &mut symbol, &mut current_access);
        }
    }

    ctx.symbols.push(symbol);
}

fn extract_bases(ctx: &HeaderContext<'_>, type_node: Node<'_>) -> Vec<String> {
    let Some(clause) = find_named_child(type_node, |c| c.kind() == "base_class_clause") else {
        return Vec::new();
    };
    let mut bases = Vec::new();
    let mut cursor = clause.walk();
    for child in clause.named_children(&mut cursor) {
        if matches!(child.kind(), "access_specifier" | "virtual" | "comment") {
            continue;
        }
        let text = collapse_whitespace(ctx.sanitized_node_text(child));
        if !text.is_empty() {
            bases.push(text);
        }
    }
    bases
}

fn parse_enumerators(ctx: &HeaderContext<'_>, body_node: Node<'_>, enum_symbol: &mut Symbol) {
    let mut cursor = body_node.walk();
    for child in body_node.named_children(&mut cursor) {
        if is_conditional(child) {
            parse_enumerators(ctx, child, enum_symbol);
        } else if child.kind() == "enumerator" {
            if let Some(name_node) = child.child_by_field_name("name") {
                let name = ctx.node_text(name_node).trim();
                if !name.is_empty() {
                    let sym = create_symbol(
                        ctx,
                        SymbolKind::Enumerator,
                        name,
                        &enum_symbol.qualified_name,
                        child,
                        child.start_byte(),
                        child.end_byte(),
                        enum_symbol.access,
                        &enum_symbol.audience,
                        Vec::new(),
                        None,
                        None,
                    );
                    enum_symbol.members.push(sym);
                }
            }
        }
    }
}

fn parse_type_members(
    ctx: &mut HeaderContext<'_>,
    body_node: Node<'_>,
    parent: &mut Symbol,
    current_access: &mut Access,
) {
    let mut cursor = body_node.walk();
    for child in body_node.named_children(&mut cursor) {
        if child.kind() == "access_specifier" {
            let txt = ctx.sanitized_node_text(child).trim_start();
            if txt.starts_with("public") {
                *current_access = Access::Public;
            } else if txt.starts_with("protected") {
                *current_access = Access::Protected;
            } else if txt.starts_with("private") {
                *current_access = Access::Private;
            }
        } else if is_conditional(child) {
            parse_type_members(ctx, child, parent, current_access);
        } else if child.kind() == "friend_declaration" {
            // A friend function with a body or `= default` is a member regardless of access label.
            let func = find_named_child(child, |c| {
                c.kind() == "function_definition"
                    || (c.kind() == "declaration"
                        && is_defaulted_friend_decl(ctx.sanitized_node_text(c)))
            });
            if let Some(func_node) = func {
                if let Some(friend) = parse_function(
                    ctx,
                    func_node,
                    child.start_byte(),
                    &[],
                    SymbolKind::Method,
                    &parent.qualified_name,
                    Access::Public,
                    &parent.audience,
                ) {
                    parent.members.push(friend);
                }
            }
        } else if ctx.is_access_allowed(*current_access) {
            let broken = if is_type_specifier(child) || is_container(child) {
                None
            } else {
                syntax_error(child)
            };
            let before = parent.members.len();
            parse_member(ctx, child, child.start_byte(), &[], parent, *current_access);
            if let Some(error) = broken {
                ctx.report(child, error, parent.members.len() > before);
            }
        }
    }
}

fn is_defaulted_friend_decl(text: &str) -> bool {
    let Some(close_paren) = text.rfind(')') else {
        return false;
    };
    let tail = text[close_paren + 1..].trim();
    let Some(tail) = tail.strip_suffix(';') else {
        return false;
    };
    let tail = tail.trim_end();
    if let Some(before_default) = tail.strip_suffix("default") {
        if let Some(before_eq) = before_default.trim_end().strip_suffix('=') {
            return !before_eq.contains('(') && !before_eq.contains(')');
        }
    }
    false
}

fn parse_member(
    ctx: &mut HeaderContext<'_>,
    node: Node<'_>,
    start: usize,
    template_params: &[String],
    parent: &mut Symbol,
    access: Access,
) {
    if is_type_specifier(node) {
        parse_type(
            ctx,
            node,
            start,
            template_params,
            &parent.qualified_name,
            &parent.qualified_name,
            access,
            &parent.audience,
        );
        return;
    }

    match node.kind() {
        "template_declaration" => {
            let mut combined = template_params.to_vec();
            combined.extend(extract_template_parameters(ctx, node));
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                parse_member(ctx, child, start, &combined, parent, access);
            }
        }

        "field_declaration" | "declaration" | "function_definition" => {
            let inner_type = find_named_child(node, |c| {
                is_type_specifier(c) && c.child_by_field_name("body").is_some()
            });
            if let Some(inner) = inner_type {
                if inner.child_by_field_name("name").is_some() {
                    parse_type(
                        ctx,
                        inner,
                        start,
                        template_params,
                        &parent.qualified_name,
                        &parent.qualified_name,
                        access,
                        &parent.audience,
                    );
                } else if node.child_by_field_name("declarator").is_none()
                    && inner.kind() != "enum_specifier"
                {
                    // Anonymous union/struct: its members belong directly to the enclosing type.
                    if let Some(body) = inner.child_by_field_name("body") {
                        let mut anon_access = access;
                        parse_type_members(ctx, body, parent, &mut anon_access);
                    }
                    return;
                }
            }

            let member = parse_function(
                ctx,
                node,
                start,
                template_params,
                SymbolKind::Method,
                &parent.qualified_name,
                access,
                &parent.audience,
            )
            .or_else(|| {
                parse_variable(
                    ctx,
                    node,
                    start,
                    template_params,
                    inner_type,
                    true,
                    &parent.qualified_name,
                    access,
                    &parent.audience,
                )
            });
            if let Some(m) = member {
                parent.members.push(m);
            }
        }

        "alias_declaration" | "type_definition" | "using_declaration" => {
            if let Some(alias) = parse_alias(
                ctx,
                node,
                start,
                template_params,
                &parent.qualified_name,
                access,
                &parent.audience,
            ) {
                parent.members.push(alias);
            }
        }

        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_function(
    ctx: &HeaderContext<'_>,
    node: Node<'_>,
    start: usize,
    template_params: &[String],
    kind: SymbolKind,
    scope: &str,
    access: Access,
    default_audience: &str,
) -> Option<Symbol> {
    let declarator = node.child_by_field_name("declarator")?;
    let (name, parameters, is_cast_or_ctor_dtor, func_decl_opt) =
        if let Some(cast) = find_declarator(Some(declarator), "operator_cast") {
            let end_node = find_declarator(Some(cast), "abstract_function_declarator");
            let end_byte = end_node
                .map(|n| n.start_byte())
                .unwrap_or_else(|| cast.end_byte());
            let cast_name = collapse_whitespace(ctx.text_slice(cast.start_byte(), end_byte));
            (cast_name, Vec::new(), true, None)
        } else {
            let func = find_function_declarator(Some(declarator))?;
            let name_node = func.child_by_field_name("declarator")?;
            if matches!(
                name_node.kind(),
                "parenthesized_declarator" | "qualified_identifier"
            ) {
                return None;
            }
            if kind == SymbolKind::Function && node.child_by_field_name("type").is_none() {
                // Deduction guide or malformed free declaration without return type.
                return None;
            }
            let raw_name = collapse_whitespace(ctx.node_text(name_node));
            let is_ctor_or_dtor = node.child_by_field_name("type").is_none();
            let params = extract_parameters(ctx, func);
            (raw_name, params, is_ctor_or_dtor, Some(func))
        };

    if name.is_empty() {
        return None;
    }

    let body = find_named_child(node, |c| {
        matches!(
            c.kind(),
            "compound_statement" | "field_initializer_list" | "try_statement"
        )
    });
    let signature_end = body
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let mut signature = ctx.signature(start, signature_end);
    if body.is_some() {
        signature.push(';');
    }

    let return_type = if is_cast_or_ctor_dtor {
        None
    } else {
        extract_function_return_type(ctx, node, declarator, func_decl_opt)
    };

    let qname = qualify(scope, &name);
    let param_types: Vec<&str> = parameters.iter().map(|p| p.ty.as_str()).collect();
    let stable_id = format!("{qname}({})", param_types.join(", "));

    Some(Symbol {
        id: stable_id,
        kind,
        kind_label: None,
        name,
        qualified_name: qname,
        language: "cpp".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location(start),
        signature,
        comment: ctx.comments.find(start, node.end_byte(), true),
        audience: ctx.resolve_audience(start, signature_end, default_audience),
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: template_params.to_vec(),
        parameters,
        return_type,
        bases: Vec::new(),
        deprecated: ctx.resolve_deprecation(start, signature_end),
        members: Vec::new(),
    })
}

fn extract_function_return_type(
    ctx: &HeaderContext<'_>,
    decl_node: Node<'_>,
    outer_declarator: Node<'_>,
    func_declarator: Option<Node<'_>>,
) -> Option<String> {
    // Check trailing return type (`auto Foo() -> int`) first.
    if let Some(func) = func_declarator {
        if let Some(trailing) = find_named_child(func, |c| c.kind() == "trailing_return_type") {
            let txt = collapse_whitespace(ctx.sanitized_node_text(trailing));
            let trimmed = txt.strip_prefix("->").unwrap_or(&txt).trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    extract_decl_type(ctx, decl_node, outer_declarator, func_declarator)
}

/// Builds a type string like `const uint8_t*` or `T&` from the declaration's `type` field,
/// leading `const`/`volatile` qualifiers, and pointer/reference wrappers around the target declarator.
fn extract_decl_type(
    ctx: &HeaderContext<'_>,
    decl_node: Node<'_>,
    outer_declarator: Node<'_>,
    stop_at: Option<Node<'_>>,
) -> Option<String> {
    let type_node = decl_node.child_by_field_name("type")?;
    let base_type = collapse_whitespace(ctx.sanitized_node_text(type_node));
    if base_type.is_empty() {
        return None;
    }

    let mut prefix_quals = Vec::new();
    let mut suffix_quals = Vec::new();
    let mut cursor = decl_node.walk();
    for child in decl_node.named_children(&mut cursor) {
        if child.kind() == "type_qualifier" {
            let q = ctx.sanitized_node_text(child).trim();
            if matches!(q, "const" | "volatile") {
                if child.end_byte() <= type_node.start_byte() {
                    prefix_quals.push(q);
                } else if child.start_byte() >= type_node.end_byte()
                    && child.end_byte() <= outer_declarator.start_byte()
                {
                    suffix_quals.push(q);
                }
            }
        }
    }

    let mut ptr_suffix = String::new();
    let mut cur = Some(outer_declarator);
    while let Some(d) = cur {
        if let Some(stop) = stop_at {
            if d.id() == stop.id() {
                break;
            }
        }
        match d.kind() {
            "init_declarator" => {
                cur = d.child_by_field_name("declarator");
                continue;
            }
            "pointer_declarator" => {
                ptr_suffix.push('*');
                let mut pc = d.walk();
                for ch in d.named_children(&mut pc) {
                    if ch.kind() == "type_qualifier" {
                        let q = ctx.sanitized_node_text(ch).trim();
                        if matches!(q, "const" | "volatile") {
                            ptr_suffix.push(' ');
                            ptr_suffix.push_str(q);
                        }
                    }
                }
                cur = inner_declarator(d);
            }
            "reference_declarator" => {
                let raw = ctx.sanitized_node_text(d);
                if raw.trim_start().starts_with("&&") {
                    ptr_suffix.push_str("&&");
                } else {
                    ptr_suffix.push('&');
                }
                cur = inner_declarator(d);
            }
            _ => break,
        }
    }

    let mut out = String::new();
    for q in prefix_quals {
        out.push_str(q);
        out.push(' ');
    }
    out.push_str(&base_type);
    for q in suffix_quals {
        out.push(' ');
        out.push_str(q);
    }
    out.push_str(&ptr_suffix);
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn parse_variable(
    ctx: &HeaderContext<'_>,
    node: Node<'_>,
    start: usize,
    template_params: &[String],
    inner_type: Option<Node<'_>>,
    is_member: bool,
    scope: &str,
    access: Access,
    default_audience: &str,
) -> Option<Symbol> {
    let declarator = node.child_by_field_name("declarator")?;
    let name_node = find_declared_name(Some(declarator))?;
    if node.kind() == "function_definition" || node.child_by_field_name("type").is_none() {
        return None;
    }
    if !is_member && find_declarator(Some(declarator), "qualified_identifier").is_some() {
        return None;
    }
    if let Some(func) = find_function_declarator(Some(declarator)) {
        if func
            .child_by_field_name("declarator")
            .is_none_or(|d| d.kind() != "parenthesized_declarator")
        {
            return None;
        }
    }

    let is_constant = has_named_child(node, |c| {
        c.kind() == "type_qualifier" && ctx.sanitized_node_text(c).trim() == "constexpr"
    }) || (has_named_child(node, |c| {
        c.kind() == "type_qualifier" && ctx.sanitized_node_text(c).trim() == "const"
    }) && find_declarator(Some(declarator), "pointer_declarator")
        .is_none());

    let (signature, return_type) = if let Some(inner) = inner_type {
        if let Some(type_name_node) = inner.child_by_field_name("name") {
            let tname = collapse_whitespace(ctx.node_text(type_name_node));
            let tail = ctx.signature(inner.end_byte(), node.end_byte());
            (format!("{tname} {tail}"), Some(tname))
        } else {
            let sig = variable_signature(ctx, node, start, declarator);
            let rty = extract_decl_type(ctx, node, declarator, Some(name_node));
            (sig, rty)
        }
    } else {
        let sig = variable_signature(ctx, node, start, declarator);
        let rty = extract_decl_type(ctx, node, declarator, Some(name_node));
        (sig, rty)
    };

    let kind = if is_member {
        SymbolKind::Field
    } else if is_constant {
        SymbolKind::Constant
    } else {
        SymbolKind::Variable
    };

    let name = ctx.node_text(name_node).trim();
    if name.is_empty() {
        return None;
    }

    Some(create_symbol(
        ctx,
        kind,
        name,
        scope,
        node,
        start,
        node.end_byte(),
        access,
        default_audience,
        template_params.to_vec(),
        return_type,
        Some(signature),
    ))
}

fn variable_signature(
    ctx: &HeaderContext<'_>,
    node: Node<'_>,
    start: usize,
    declarator: Node<'_>,
) -> String {
    let sig = ctx.signature(start, node.end_byte());
    let newline_count = sig.bytes().filter(|&b| b == b'\n').count();
    if contains_node_kind(node, "lambda_expression")
        || contains_conditional_value(&sig)
        || newline_count >= ctx.config.cpp.max_value_lines
    {
        let end = if declarator.kind() == "init_declarator" {
            declarator
                .child_by_field_name("declarator")
                .map(|d| d.end_byte())
                .unwrap_or_else(|| declarator.end_byte())
        } else {
            declarator.end_byte()
        };
        format!("{};", ctx.signature(start, end))
    } else {
        sig
    }
}

fn contains_conditional_value(sig: &str) -> bool {
    sig.lines().any(|line| {
        let t = line.trim_start_matches([' ', '\t']);
        if let Some(rest) = t.strip_prefix('#') {
            rest.trim_start_matches([' ', '\t']).starts_with("if")
        } else {
            false
        }
    })
}

fn contains_node_kind(node: Node<'_>, kind: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == kind || contains_node_kind(child, kind) {
            return true;
        }
    }
    false
}

fn parse_alias(
    ctx: &HeaderContext<'_>,
    node: Node<'_>,
    start: usize,
    template_params: &[String],
    scope: &str,
    access: Access,
    default_audience: &str,
) -> Option<Symbol> {
    let name = if node.kind() == "using_declaration" {
        let text = ctx.sanitized_node_text(node).trim_start();
        if let Some(after_using) = text.strip_prefix("using") {
            let after_using = after_using.trim_start();
            if after_using.starts_with("namespace")
                && after_using[9..].starts_with(|c: char| c.is_whitespace())
                || after_using.starts_with("enum")
                    && after_using[4..].starts_with(|c: char| c.is_whitespace())
            {
                return None;
            }
        }
        let target = node.named_child(0)?;
        if target.kind() != "qualified_identifier" {
            return None;
        }
        let target_text = ctx.node_text(target);
        let pos = target_text.rfind("::")?;
        target_text[pos + 2..].trim().to_string()
    } else if node.kind() == "alias_declaration" {
        node.child_by_field_name("name")
            .map(|n| ctx.node_text(n).trim().to_string())
            .unwrap_or_default()
    } else {
        // type_definition (`typedef ... Name;`)
        find_declared_name(node.child_by_field_name("declarator"))
            .map(|n| ctx.node_text(n).trim().to_string())
            .unwrap_or_default()
    };

    if name.is_empty() {
        return None;
    }

    Some(create_symbol(
        ctx,
        SymbolKind::Alias,
        &name,
        scope,
        node,
        start,
        node.end_byte(),
        access,
        default_audience,
        template_params.to_vec(),
        None,
        None,
    ))
}

fn is_name_node(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "identifier" | "field_identifier" | "type_identifier"
    )
}

fn inner_declarator(declarator: Node<'_>) -> Option<Node<'_>> {
    if let Some(d) = declarator.child_by_field_name("declarator") {
        return Some(d);
    }
    find_named_child(declarator, |c| {
        is_name_node(c) || c.kind().ends_with("_declarator")
    })
}

fn find_declarator<'a>(mut declarator: Option<Node<'a>>, kind: &str) -> Option<Node<'a>> {
    while let Some(d) = declarator {
        if d.kind() == kind {
            return Some(d);
        }
        declarator = inner_declarator(d);
    }
    None
}

fn find_function_declarator<'a>(mut declarator: Option<Node<'a>>) -> Option<Node<'a>> {
    let mut found = None;
    while let Some(d) = find_declarator(declarator, "function_declarator") {
        found = Some(d);
        declarator = inner_declarator(d);
    }
    found
}

fn find_declared_name<'a>(mut declarator: Option<Node<'a>>) -> Option<Node<'a>> {
    while let Some(d) = declarator {
        if is_name_node(d) {
            return Some(d);
        }
        declarator = inner_declarator(d);
    }
    None
}

fn is_parameter(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "parameter_declaration"
            | "optional_parameter_declaration"
            | "variadic_parameter_declaration"
    )
}

fn find_parameter_name<'a>(ctx: &HeaderContext<'_>, parameter: Node<'a>) -> Option<Node<'a>> {
    if let Some(name) = find_declared_name(parameter.child_by_field_name("declarator")) {
        return Some(name);
    }
    // `restrict` is a C keyword for tree-sitter-cpp, but a valid parameter name in C++.
    let mut last_restrict = None;
    let mut cursor = parameter.walk();
    for child in parameter.named_children(&mut cursor) {
        if child.kind() == "type_qualifier" && ctx.sanitized_node_text(child).trim() == "restrict" {
            last_restrict = Some(child);
        }
    }
    last_restrict
}

fn collect_parameter_names<'a>(ctx: &HeaderContext<'_>, node: Node<'a>, names: &mut Vec<Node<'a>>) {
    if is_parameter(node) {
        if let Some(name) = find_parameter_name(ctx, node) {
            names.push(name);
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_parameter_names(ctx, child, names);
    }
}

fn parameter_type(ctx: &HeaderContext<'_>, parameter: Node<'_>, length: usize) -> String {
    let mut names = Vec::new();
    collect_parameter_names(ctx, parameter, &mut names);

    let base_start = parameter.start_byte();
    let full = ctx.sanitized_node_text(parameter);
    let mut ty = full[..length.min(full.len())].to_string();

    // Remove parameter names from right to left so byte offsets remain valid.
    names.sort_by_key(|a| std::cmp::Reverse(a.start_byte()));
    for name in names {
        let rel_start = name.start_byte().saturating_sub(base_start);
        let rel_end = name.end_byte().saturating_sub(base_start);
        if rel_end <= ty.len() && rel_start <= rel_end {
            ty.replace_range(rel_start..rel_end, "");
        }
    }

    let collapsed = collapse_whitespace(&ty);
    normalize_type_spacing(&collapsed)
}

fn extract_parameters(ctx: &HeaderContext<'_>, func_decl: Node<'_>) -> Vec<Parameter> {
    let mut result = Vec::new();
    let Some(param_list) = func_decl.child_by_field_name("parameters") else {
        return result;
    };
    let mut cursor = param_list.walk();
    for pnode in param_list.children(&mut cursor) {
        if matches!(pnode.kind(), "..." | "variadic_parameter") {
            result.push(Parameter {
                name: String::new(),
                ty: "...".to_string(),
                default: None,
            });
            continue;
        }
        if !is_parameter(pnode) {
            continue;
        }
        let full_text = ctx.sanitized_node_text(pnode).trim_end();
        if full_text == "void" {
            continue;
        }

        let mut default = None;
        let mut type_len = full_text.len();
        if pnode.kind() == "optional_parameter_declaration" {
            if let Some(def_node) = pnode.child_by_field_name("default_value") {
                default = Some(ctx.node_text(def_node).trim().to_string());
                let rel_start = def_node.start_byte().saturating_sub(pnode.start_byte());
                // Find the `=` immediately before `default_value`.
                if let Some(eq) = full_text[..rel_start.min(full_text.len())].rfind('=') {
                    type_len = full_text[..eq].trim_end().len();
                }
            } else if let Some(eq) = full_text.find('=') {
                type_len = full_text[..eq].trim_end().len();
            }
        }

        let name = find_parameter_name(ctx, pnode)
            .map(|n| ctx.node_text(n).trim().to_string())
            .unwrap_or_default();
        let ty = parameter_type(ctx, pnode, type_len);
        result.push(Parameter { name, ty, default });
    }
    result
}
