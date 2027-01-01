//! Tree-sitter Lua extractor.
//! Rules: docs/design/symbol-index.md ("Lua rules", "Stable id", "Structure", "Audience").

use std::collections::{HashMap, HashSet};
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

use crate::config::Config;
use crate::extract::text::{
    access_name, normalize_source, normalize_type_spacing, qualify, safe_slice,
};
use crate::extract::{ExtractResult, FileContext, RawImport};
use crate::symbols::{Access, Parameter, SourceLocation, Symbol, SymbolKind};

const COMMENT_QUERY: &str = "(comment) @c";
const CALL_QUERY: &str = "(function_call) @call";

/// Reusable Lua parser and compiled tree-sitter queries.
pub struct LuaExtractor {
    parser: Parser,
    comment_query: Query,
    call_query: Query,
}

impl LuaExtractor {
    pub fn new() -> Result<Self, String> {
        let language: Language = tree_sitter_lua::LANGUAGE.into();
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|e| format!("lua parser init: {e}"))?;
        let comment_query =
            Query::new(&language, COMMENT_QUERY).map_err(|e| format!("lua comment query: {e}"))?;
        let call_query =
            Query::new(&language, CALL_QUERY).map_err(|e| format!("lua call query: {e}"))?;
        Ok(Self {
            parser,
            comment_query,
            call_query,
        })
    }

    /// Extracts unmerged symbols and raw `require(...)` imports from one Lua source file.
    pub fn extract(&mut self, file: &FileContext<'_>) -> Result<ExtractResult, String> {
        let source = normalize_source(file.text);
        if source.trim().is_empty() {
            return Ok(ExtractResult::default());
        }

        let Some(tree) = self.parser.parse(&source, None) else {
            return Err(format!("lua parse failed: {}", file.file_path));
        };

        let root = tree.root_node();
        let imports = collect_requires(&source, root, &self.call_query);
        let comments = LuaComments::new(
            &source,
            root,
            &self.comment_query,
            &file.config.lua.comment_skip,
        );

        let audience = file.forced_audience.unwrap_or(file.default_audience);
        let file_scope = compute_file_scope(file.module, file.header);

        let mut ctx = LuaContext {
            text: &source,
            comments: &comments,
            config: file.config,
            file_path: file.file_path,
            header: file.header,
            module: file.module,
            audience,
            is_meta: comments.is_meta,
            file_scope,
            consumed_blocks: HashSet::new(),
            containers: Vec::new(),
            var_to_container: HashMap::new(),
            extra_symbols: Vec::new(),
            free_functions: Vec::new(),
        };

        extract_chunk(&mut ctx, root);

        let symbols = ctx.finish();
        Ok(ExtractResult {
            symbols,
            imports,
            diagnostics: Vec::new(),
        })
    }
}

// ---------------------------------------------------------------------------
// Extraction state and container model
// ---------------------------------------------------------------------------

struct Container {
    symbol: Symbol,
    /// True when this container is the implicit file-level module (not a returned table).
    is_file_module: bool,
    /// True when this container is explicitly returned (`return M` or `return { ... }`).
    is_returned: bool,
    /// True when the container was created directly by a declaration (vs implicit).
    explicit: bool,
}

enum ReturnedTarget {
    None,
    /// `return M` where `M` is a top-level variable name.
    Var(String, u32),
    /// `return { ... }` directly returning an inline table constructor.
    InlineTable(usize),
}

struct LuaContext<'a> {
    text: &'a str,
    comments: &'a LuaComments,
    config: &'a Config,
    file_path: &'a str,
    header: &'a str,
    module: &'a str,
    audience: &'a str,
    is_meta: bool,
    file_scope: String,
    consumed_blocks: HashSet<usize>,
    containers: Vec<Container>,
    var_to_container: HashMap<String, usize>,
    extra_symbols: Vec<Symbol>,
    free_functions: Vec<Symbol>,
}

impl<'a> LuaContext<'a> {
    fn slice(&self, start: usize, end: usize) -> &'a str {
        safe_slice(self.text, start, end)
    }

    fn node_text(&self, node: Node<'_>) -> &'a str {
        self.slice(node.start_byte(), node.end_byte())
    }

    fn line_of(&self, byte_offset: usize) -> u32 {
        self.comments.line_number(byte_offset)
    }

    fn location_line(&self, line: u32) -> SourceLocation {
        SourceLocation {
            file: self.file_path.to_string(),
            line: line.max(1),
        }
    }

    fn is_access_allowed(&self, access: Access) -> bool {
        let name = access_name(access);
        self.config.lua.access.iter().any(|a| a == name)
    }

    fn take_doc_above(&mut self, start_line: u32) -> Option<DocBlock> {
        let idx = self.comments.block_ending_before(start_line)?;
        if self.consumed_blocks.insert(idx) {
            Some(self.comments.blocks[idx].parsed.clone())
        } else {
            None
        }
    }

    fn qualify_in_file(&self, name: &str) -> String {
        if self.is_meta || self.file_scope.is_empty() {
            name.to_string()
        } else {
            qualify(&self.file_scope, name)
        }
    }

    fn ensure_file_module(&mut self, line: u32) -> usize {
        if let Some(idx) = self.containers.iter().position(|c| c.is_file_module) {
            return idx;
        }
        let qname = self.file_scope.clone();
        let name = short_name(&qname).to_string();
        let sym = Symbol {
            id: qname.clone(),
            kind: SymbolKind::Module,
            kind_label: None,
            name,
            qualified_name: qname.clone(),
            language: "lua".to_string(),
            module: self.module.to_string(),
            header: self.header.to_string(),
            source: self.location_line(line),
            signature: format!("module {qname}"),
            comment: String::new(),
            audience: self.audience.to_string(),
            access: Access::Public,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: None,
            bases: Vec::new(),
            deprecated: None,
            members: Vec::new(),
        };
        let idx = self.containers.len();
        self.containers.push(Container {
            symbol: sym,
            is_file_module: true,
            is_returned: false,
            explicit: false,
        });
        idx
    }

    fn add_member_to_container(&mut self, container_idx: usize, member: Symbol) {
        let c = &mut self.containers[container_idx];
        // If a `---@field` and an explicit assignment share the same field id, enrich in place.
        if member.kind == SymbolKind::Field {
            if let Some(existing) = c
                .symbol
                .members
                .iter_mut()
                .find(|m| m.kind == SymbolKind::Field && m.id == member.id)
            {
                if existing.return_type.is_none() && member.return_type.is_some() {
                    existing.return_type = member.return_type;
                }
                if !member.comment.is_empty() {
                    if existing.comment.is_empty() {
                        existing.comment = member.comment;
                    } else if existing.comment != member.comment {
                        existing.comment.push_str("\n\n");
                        existing.comment.push_str(&member.comment);
                    }
                }
                if existing.deprecated.is_none() && member.deprecated.is_some() {
                    existing.deprecated = member.deprecated;
                }
                return;
            }
        }
        c.symbol.members.push(member);
    }

    fn finish(mut self) -> Vec<Symbol> {
        let mut out = Vec::new();

        let containers = std::mem::take(&mut self.containers);
        for container in containers {
            if !self.is_access_allowed(container.symbol.access) {
                continue;
            }
            if container.is_file_module
                && !container.is_returned
                && container.symbol.members.is_empty()
                && container.symbol.comment.is_empty()
                && !container.explicit
            {
                continue;
            }
            out.push(container.symbol);
        }

        // Group top-level free functions (e.g. `---@meta` global functions) into FunctionGroups.
        let mut group_order: Vec<String> = Vec::new();
        let mut groups: HashMap<String, Vec<Symbol>> = HashMap::new();
        for func in self.free_functions.drain(..) {
            if !groups.contains_key(&func.qualified_name) {
                group_order.push(func.qualified_name.clone());
            }
            groups
                .entry(func.qualified_name.clone())
                .or_default()
                .push(func);
        }
        for qname in group_order {
            if let Some(funcs) = groups.remove(&qname) {
                if let Some(first) = funcs.first() {
                    out.push(Symbol {
                        id: qname.clone(),
                        kind: SymbolKind::FunctionGroup,
                        kind_label: None,
                        name: first.name.clone(),
                        qualified_name: qname,
                        language: "lua".to_string(),
                        module: first.module.clone(),
                        header: first.header.clone(),
                        source: first.source.clone(),
                        signature: first.signature.clone(),
                        comment: String::new(),
                        audience: first.audience.clone(),
                        access: first.access,
                        is_definition: true,
                        enclosing_type: String::new(),
                        template_parameters: Vec::new(),
                        parameters: Vec::new(),
                        return_type: None,
                        bases: Vec::new(),
                        deprecated: first.deprecated.clone(),
                        members: funcs,
                    });
                }
            }
        }

        out.extend(self.extra_symbols);

        // Clear `enclosing_type` if the enclosing module/type was omitted (e.g. empty script shell).
        let emitted_names: HashSet<String> = out.iter().map(|s| s.qualified_name.clone()).collect();
        for sym in &mut out {
            if !sym.enclosing_type.is_empty() && !emitted_names.contains(&sym.enclosing_type) {
                sym.enclosing_type.clear();
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Top-level chunk walk
// ---------------------------------------------------------------------------

fn extract_chunk(ctx: &mut LuaContext<'_>, root: Node<'_>) {
    let stmts = collect_top_level_statements(root);
    let first_stmt_line = stmts
        .first()
        .map(|n| ctx.line_of(n.start_byte()))
        .unwrap_or(u32::MAX);

    let returned = detect_returned_target(ctx, &stmts);
    let returned_var_name = match &returned {
        ReturnedTarget::Var(name, _) => Some(name.clone()),
        _ => None,
    };

    // Pre-scan which table variable names receive member assignments/functions later in the file.
    let tables_with_attached_members = scan_tables_with_members(ctx, &stmts);

    // Track private/hidden table names so members assigned to `---@private` tables are also dropped.
    let mut hidden_tables: HashSet<String> = HashSet::new();

    // First, walk all top-level statements in source order.
    for &stmt in &stmts {
        match stmt.kind() {
            "variable_declaration" => {
                handle_variable_declaration(
                    ctx,
                    stmt,
                    returned_var_name.as_deref(),
                    &mut hidden_tables,
                );
            }
            "assignment_statement" => {
                handle_assignment_statement(
                    ctx,
                    stmt,
                    false,
                    returned_var_name.as_deref(),
                    &tables_with_attached_members,
                    &mut hidden_tables,
                );
            }
            "function_declaration" => {
                handle_function_declaration(ctx, stmt, &hidden_tables);
            }
            "return_statement" => {
                if let ReturnedTarget::InlineTable(tbl_id) = returned {
                    if let Some(tbl_node) = find_return_table_node(stmt, tbl_id) {
                        handle_inline_return_table(ctx, stmt, tbl_node);
                    }
                }
            }
            _ => {}
        }
    }

    // If `return M` returned a variable that wasn't initialized via a table constructor (e.g.
    // `local M = setmetatable({}, Base)` or bare `local M`), ensure a container exists for it.
    if let ReturnedTarget::Var(ref var_name, ret_line) = returned {
        if !ctx.var_to_container.contains_key(var_name) && !hidden_tables.contains(var_name) {
            let qname = ctx.file_scope.clone();
            let name = short_name(&qname).to_string();
            let sym = Symbol {
                id: qname.clone(),
                kind: SymbolKind::Module,
                kind_label: None,
                name,
                qualified_name: qname,
                language: "lua".to_string(),
                module: ctx.module.to_string(),
                header: ctx.header.to_string(),
                source: ctx.location_line(ret_line),
                signature: format!("return {var_name}"),
                comment: String::new(),
                audience: ctx.audience.to_string(),
                access: Access::Public,
                is_definition: true,
                enclosing_type: String::new(),
                template_parameters: Vec::new(),
                parameters: Vec::new(),
                return_type: None,
                bases: Vec::new(),
                deprecated: None,
                members: Vec::new(),
            };
            let idx = ctx.containers.len();
            ctx.containers.push(Container {
                symbol: sym,
                is_file_module: true,
                is_returned: true,
                explicit: true,
            });
            ctx.var_to_container.insert(var_name.clone(), idx);
        }
    }

    // Attach file-top module comment (Rule 6: "The comment at the top of a file belongs to the
    // module, except lines of [lua] comment_skip").
    if !ctx.is_meta {
        let top_comment = collect_file_top_comment(ctx, first_stmt_line);
        if !top_comment.is_empty() {
            if let Some(mod_idx) = ctx
                .containers
                .iter()
                .position(|c| c.is_returned || c.is_file_module)
            {
                let existing = &mut ctx.containers[mod_idx].symbol.comment;
                if existing.is_empty() {
                    *existing = top_comment;
                } else if *existing != top_comment {
                    *existing = format!("{top_comment}\n\n{existing}");
                }
            } else {
                let mod_idx = ctx.ensure_file_module(1);
                ctx.containers[mod_idx].symbol.comment = top_comment;
            }
        }
    }

    // Emit standalone `---@class` shapes (comment blocks with `---@class` not attached to a table).
    extract_standalone_class_shapes(ctx);
}

fn collect_top_level_statements(root: Node<'_>) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.is_named() && child.kind() != "comment" && child.kind() != "hash_bang_line" {
            out.push(child);
        }
    }
    out
}

fn detect_returned_target(ctx: &LuaContext<'_>, stmts: &[Node<'_>]) -> ReturnedTarget {
    let Some(ret_stmt) = stmts.iter().rev().find(|n| n.kind() == "return_statement") else {
        return ReturnedTarget::None;
    };
    let mut cursor = ret_stmt.walk();
    let expr_list = ret_stmt
        .children(&mut cursor)
        .find(|c| c.kind() == "expression_list");
    let Some(expr_list) = expr_list else {
        return ReturnedTarget::None;
    };
    let mut ec = expr_list.walk();
    let first_expr = expr_list.children(&mut ec).find(|c| c.is_named());
    let Some(expr) = first_expr else {
        return ReturnedTarget::None;
    };
    match expr.kind() {
        "identifier" => {
            let name = ctx.node_text(expr).trim().to_string();
            if name.is_empty() {
                ReturnedTarget::None
            } else {
                ReturnedTarget::Var(name, ctx.line_of(ret_stmt.start_byte()))
            }
        }
        "table_constructor" => ReturnedTarget::InlineTable(expr.id()),
        _ => ReturnedTarget::None,
    }
}

fn find_return_table_node<'a>(ret_stmt: Node<'a>, tbl_id: usize) -> Option<Node<'a>> {
    let expr_list = {
        let mut cursor = ret_stmt.walk();
        let found = ret_stmt
            .children(&mut cursor)
            .find(|c| c.kind() == "expression_list");
        found
    }?;
    let mut ec = expr_list.walk();
    let found = expr_list
        .children(&mut ec)
        .find(|c| c.kind() == "table_constructor" && c.id() == tbl_id);
    found
}

fn scan_tables_with_members(ctx: &LuaContext<'_>, stmts: &[Node<'_>]) -> HashSet<String> {
    let mut names = HashSet::new();
    for &stmt in stmts {
        match stmt.kind() {
            "function_declaration" => {
                if let Some(name_node) = stmt.child_by_field_name("name") {
                    if let Some((table, _)) = split_table_member_name(ctx, name_node) {
                        names.insert(table);
                    }
                }
            }
            "assignment_statement" => {
                for (lhs, _) in assignment_pairs(stmt) {
                    if let Some((table, _)) = split_table_member_name(ctx, lhs) {
                        names.insert(table);
                    }
                }
            }
            _ => {}
        }
    }
    names
}

fn handle_variable_declaration(
    ctx: &mut LuaContext<'_>,
    stmt: Node<'_>,
    returned_var: Option<&str>,
    hidden_tables: &mut HashSet<String>,
) {
    let assign = {
        let mut cursor = stmt.walk();
        let found = stmt
            .children(&mut cursor)
            .find(|c| c.kind() == "assignment_statement");
        found
    };
    if let Some(assign) = assign {
        handle_assignment_statement(
            ctx,
            assign,
            true,
            returned_var,
            &HashSet::new(),
            hidden_tables,
        );
    }
}

fn handle_assignment_statement(
    ctx: &mut LuaContext<'_>,
    stmt: Node<'_>,
    is_local: bool,
    returned_var: Option<&str>,
    tables_with_members: &HashSet<String>,
    hidden_tables: &mut HashSet<String>,
) {
    let start_line = ctx.line_of(stmt.start_byte());
    let pairs = assignment_pairs(stmt);
    if pairs.is_empty() {
        return;
    }

    // Peek whether the doc comment above has a `---@class` annotation.
    let has_class_above = ctx
        .comments
        .block_ending_before(start_line)
        .is_some_and(|idx| {
            !ctx.consumed_blocks.contains(&idx) && ctx.comments.blocks[idx].parsed.class.is_some()
        });

    for (pair_idx, (lhs, rhs_opt)) in pairs.into_iter().enumerate() {
        let doc = if pair_idx == 0 {
            ctx.take_doc_above(start_line)
        } else {
            None
        };
        let Some(rhs) = rhs_opt else {
            continue;
        };

        // Case 1: `T.f = ...` or `T["f"] = ...`
        if !is_local {
            if let Some((table_name, member_name)) = split_table_member_name(ctx, lhs) {
                if hidden_tables.contains(&table_name) {
                    continue;
                }
                if rhs.kind() == "function_definition" {
                    handle_assigned_member_function(
                        ctx,
                        stmt,
                        lhs,
                        rhs,
                        &table_name,
                        &member_name,
                        doc.as_ref(),
                    );
                } else {
                    handle_assigned_member_field(
                        ctx,
                        stmt,
                        lhs,
                        rhs,
                        &table_name,
                        &member_name,
                        doc.as_ref(),
                    );
                }
                continue;
            }
        }

        // Case 2: Simple identifier assignment (`local M = ...` or `M = ...`)
        if lhs.kind() != "identifier" {
            continue;
        }
        let var_name = ctx.node_text(lhs).trim().to_string();
        if var_name.is_empty() {
            continue;
        }

        let is_returned = returned_var == Some(var_name.as_str());
        let is_table_rhs =
            rhs.kind() == "table_constructor" || is_setmetatable_call(ctx, rhs) || has_class_above;

        // Case 2a: `local f = function(...) end` or `f = function(...) end`
        if rhs.kind() == "function_definition" {
            let default_access = if is_local {
                Access::Private
            } else {
                Access::Public
            };
            let access = doc
                .as_ref()
                .and_then(|d| d.access)
                .unwrap_or(default_access);
            if !ctx.is_access_allowed(access) {
                continue;
            }
            let sig_start = if is_local {
                stmt.parent()
                    .filter(|p| p.kind() == "variable_declaration")
                    .map_or(stmt.start_byte(), |p| p.start_byte())
            } else {
                lhs.start_byte()
            };
            let sig = build_func_def_signature(ctx, sig_start, rhs, doc.as_ref());
            let line = ctx.line_of(sig_start);

            if ctx.is_meta {
                let sym = build_function_symbol(
                    ctx,
                    &var_name,
                    &var_name,
                    SymbolKind::Function,
                    rhs.child_by_field_name("parameters"),
                    sig,
                    line,
                    access,
                    doc.as_ref(),
                );
                ctx.free_functions.push(sym);
            } else {
                let mod_idx = ctx
                    .containers
                    .iter()
                    .position(|c| c.is_returned)
                    .unwrap_or_else(|| ctx.ensure_file_module(line));
                let parent_qname = ctx.containers[mod_idx].symbol.qualified_name.clone();
                let qname = qualify(&parent_qname, &var_name);
                let sym = build_function_symbol(
                    ctx,
                    &var_name,
                    &qname,
                    SymbolKind::Function,
                    rhs.child_by_field_name("parameters"),
                    sig,
                    line,
                    access,
                    doc.as_ref(),
                );
                ctx.add_member_to_container(mod_idx, sym);
            }
            continue;
        }

        // Case 2b: Table declaration (returned module/class, `---@class` table, global table)
        if is_table_rhs || is_returned {
            let class_info = doc.as_ref().and_then(|d| d.class.as_ref());
            let has_class = class_info.is_some();

            // Local table that is neither returned nor annotated with `---@class` is internal state.
            if is_local && !is_returned && !has_class {
                hidden_tables.insert(var_name);
                continue;
            }

            let access = doc
                .as_ref()
                .and_then(|d| d.access)
                .unwrap_or(Access::Public);
            if !ctx.is_access_allowed(access) {
                hidden_tables.insert(var_name);
                continue;
            }

            // In a non-meta script that returns nothing, a global data-only table (no `---@class`,
            // no function fields, no attached `T.*` members) is a field of the file's module.
            let table_has_func_field =
                rhs.kind() == "table_constructor" && table_constructor_has_function(rhs);
            let is_data_only_script_global = !ctx.is_meta
                && !is_local
                && !is_returned
                && !has_class
                && !table_has_func_field
                && !tables_with_members.contains(&var_name);

            if is_data_only_script_global {
                let line = ctx.line_of(lhs.start_byte());
                let mod_idx = ctx.ensure_file_module(line);
                let parent_qname = ctx.containers[mod_idx].symbol.qualified_name.clone();
                let qname = qualify(&parent_qname, &var_name);
                let sig = build_field_signature(ctx, ctx.node_text(lhs), rhs);
                let sym = build_field_symbol(
                    ctx,
                    &var_name,
                    &qname,
                    sig,
                    line,
                    access,
                    doc.as_ref().and_then(|d| d.type_annotation.clone()),
                    doc.as_ref(),
                );
                ctx.add_member_to_container(mod_idx, sym);
                continue;
            }

            let qname = if is_returned {
                if ctx.is_meta {
                    var_name.clone()
                } else {
                    ctx.file_scope.clone()
                }
            } else {
                ctx.qualify_in_file(&var_name)
            };

            let enclosing_type = if !ctx.is_meta && !is_returned && !ctx.file_scope.is_empty() {
                // Ensure the file module exists if this is a nested class inside a non-returning script.
                if returned_var.is_none() {
                    ctx.file_scope.clone()
                } else {
                    String::new()
                }
            } else {
                String::new()
            };

            let kind = if has_class {
                SymbolKind::Class
            } else {
                SymbolKind::Module
            };

            let decl_start = if is_local {
                stmt.parent()
                    .filter(|p| p.kind() == "variable_declaration")
                    .map_or(stmt.start_byte(), |p| p.start_byte())
            } else {
                lhs.start_byte()
            };
            let line = ctx.line_of(decl_start);

            let signature = if is_returned {
                format!("local {var_name} = {{}}\nreturn {var_name}")
            } else if is_local {
                format!("local {var_name} = {{}}")
            } else {
                format!("{var_name} = {{}}")
            };

            let bases = class_info.map(|c| c.bases.clone()).unwrap_or_default();
            let comment = doc
                .as_ref()
                .map(DocBlock::format_comment)
                .unwrap_or_default();
            let deprecated = doc.as_ref().and_then(|d| d.deprecated.clone());

            let container_sym = Symbol {
                id: qname.clone(),
                kind,
                kind_label: None,
                name: short_name(&qname).to_string(),
                qualified_name: qname.clone(),
                language: "lua".to_string(),
                module: ctx.module.to_string(),
                header: ctx.header.to_string(),
                source: ctx.location_line(line),
                signature,
                comment,
                audience: ctx.audience.to_string(),
                access,
                is_definition: true,
                enclosing_type,
                template_parameters: Vec::new(),
                parameters: Vec::new(),
                return_type: None,
                bases,
                deprecated,
                members: Vec::new(),
            };

            let idx = ctx.containers.len();
            ctx.containers.push(Container {
                symbol: container_sym,
                is_file_module: is_returned,
                is_returned,
                explicit: true,
            });
            ctx.var_to_container.insert(var_name.clone(), idx);

            // Add `---@field` members from the `---@class` comment block.
            if let Some(ref d) = doc {
                add_doc_fields_to_container(ctx, idx, &d.fields);
            }

            // Add table constructor fields and functions.
            if rhs.kind() == "table_constructor" {
                extract_table_constructor_members(ctx, idx, rhs);
            }
            continue;
        }

        // Case 2c: Global non-table, non-function variable (`MAX_COUNT = 10`).
        if !is_local {
            let access = doc
                .as_ref()
                .and_then(|d| d.access)
                .unwrap_or(Access::Public);
            if !ctx.is_access_allowed(access) {
                continue;
            }
            let line = ctx.line_of(lhs.start_byte());
            let sig = build_field_signature(ctx, ctx.node_text(lhs), rhs);
            let ty = doc.as_ref().and_then(|d| d.type_annotation.clone());
            if ctx.is_meta {
                let mut sym = build_field_symbol(
                    ctx,
                    &var_name,
                    &var_name,
                    sig,
                    line,
                    access,
                    ty,
                    doc.as_ref(),
                );
                sym.kind = SymbolKind::Variable;
                ctx.extra_symbols.push(sym);
            } else {
                let mod_idx = ctx
                    .containers
                    .iter()
                    .position(|c| c.is_returned)
                    .unwrap_or_else(|| ctx.ensure_file_module(line));
                let parent_qname = ctx.containers[mod_idx].symbol.qualified_name.clone();
                let qname = qualify(&parent_qname, &var_name);
                let sym =
                    build_field_symbol(ctx, &var_name, &qname, sig, line, access, ty, doc.as_ref());
                ctx.add_member_to_container(mod_idx, sym);
            }
        }
    }
}

fn handle_inline_return_table(ctx: &mut LuaContext<'_>, ret_stmt: Node<'_>, tbl_node: Node<'_>) {
    let start_line = ctx.line_of(ret_stmt.start_byte());
    let doc = ctx.take_doc_above(start_line);
    let class_info = doc.as_ref().and_then(|d| d.class.as_ref());
    let access = doc
        .as_ref()
        .and_then(|d| d.access)
        .unwrap_or(Access::Public);
    if !ctx.is_access_allowed(access) {
        return;
    }

    let qname = ctx.file_scope.clone();
    let kind = if class_info.is_some() {
        SymbolKind::Class
    } else {
        SymbolKind::Module
    };
    let bases = class_info.map(|c| c.bases.clone()).unwrap_or_default();
    let comment = doc
        .as_ref()
        .map(DocBlock::format_comment)
        .unwrap_or_default();
    let deprecated = doc.as_ref().and_then(|d| d.deprecated.clone());

    let sym = Symbol {
        id: qname.clone(),
        kind,
        kind_label: None,
        name: short_name(&qname).to_string(),
        qualified_name: qname,
        language: "lua".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location_line(start_line),
        signature: "return {}".to_string(),
        comment,
        audience: ctx.audience.to_string(),
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters: Vec::new(),
        return_type: None,
        bases,
        deprecated,
        members: Vec::new(),
    };
    let idx = ctx.containers.len();
    ctx.containers.push(Container {
        symbol: sym,
        is_file_module: true,
        is_returned: true,
        explicit: true,
    });
    if let Some(ref d) = doc {
        add_doc_fields_to_container(ctx, idx, &d.fields);
    }
    extract_table_constructor_members(ctx, idx, tbl_node);
}

fn handle_function_declaration(
    ctx: &mut LuaContext<'_>,
    stmt: Node<'_>,
    hidden_tables: &HashSet<String>,
) {
    let start_line = ctx.line_of(stmt.start_byte());
    let doc = ctx.take_doc_above(start_line);
    let is_local = stmt.child(0).is_some_and(|c| c.kind() == "local");
    let Some(name_node) = stmt.child_by_field_name("name") else {
        return;
    };
    let params_node = stmt.child_by_field_name("parameters");
    let default_access = if is_local {
        Access::Private
    } else {
        Access::Public
    };
    let access = doc
        .as_ref()
        .and_then(|d| d.access)
        .unwrap_or(default_access);
    if !ctx.is_access_allowed(access) {
        return;
    }

    let sig = build_func_decl_signature(ctx, stmt, params_node, doc.as_ref());

    match name_node.kind() {
        "identifier" => {
            let fn_name = ctx.node_text(name_node).trim().to_string();
            if fn_name.is_empty() {
                return;
            }
            if ctx.is_meta {
                let sym = build_function_symbol(
                    ctx,
                    &fn_name,
                    &fn_name,
                    SymbolKind::Function,
                    params_node,
                    sig,
                    start_line,
                    access,
                    doc.as_ref(),
                );
                ctx.free_functions.push(sym);
            } else {
                let mod_idx = ctx
                    .containers
                    .iter()
                    .position(|c| c.is_returned)
                    .unwrap_or_else(|| ctx.ensure_file_module(start_line));
                let parent_qname = ctx.containers[mod_idx].symbol.qualified_name.clone();
                let qname = qualify(&parent_qname, &fn_name);
                let sym = build_function_symbol(
                    ctx,
                    &fn_name,
                    &qname,
                    SymbolKind::Function,
                    params_node,
                    sig,
                    start_line,
                    access,
                    doc.as_ref(),
                );
                ctx.add_member_to_container(mod_idx, sym);
            }
        }
        "dot_index_expression" | "method_index_expression" => {
            let kind = if name_node.kind() == "method_index_expression" {
                SymbolKind::Method
            } else {
                SymbolKind::Function
            };
            let Some((table_name, member_name)) = split_table_member_name(ctx, name_node) else {
                return;
            };
            if hidden_tables.contains(&table_name) {
                return;
            }
            let container_idx = resolve_or_create_table_container(ctx, &table_name, start_line);
            let parent_qname = ctx.containers[container_idx].symbol.qualified_name.clone();
            let qname = qualify(&parent_qname, &member_name);
            let sym = build_function_symbol(
                ctx,
                &member_name,
                &qname,
                kind,
                params_node,
                sig,
                start_line,
                access,
                doc.as_ref(),
            );
            ctx.add_member_to_container(container_idx, sym);
        }
        _ => {}
    }
}

fn handle_assigned_member_function(
    ctx: &mut LuaContext<'_>,
    stmt: Node<'_>,
    lhs: Node<'_>,
    rhs: Node<'_>,
    table_name: &str,
    member_name: &str,
    doc: Option<&DocBlock>,
) {
    let access = doc.and_then(|d| d.access).unwrap_or(Access::Public);
    if !ctx.is_access_allowed(access) {
        return;
    }
    let start_line = ctx.line_of(stmt.start_byte());
    let container_idx = resolve_or_create_table_container(ctx, table_name, start_line);
    let parent_qname = ctx.containers[container_idx].symbol.qualified_name.clone();
    let qname = qualify(&parent_qname, member_name);
    let sig = build_func_def_signature(ctx, lhs.start_byte(), rhs, doc);
    let sym = build_function_symbol(
        ctx,
        member_name,
        &qname,
        SymbolKind::Function,
        rhs.child_by_field_name("parameters"),
        sig,
        start_line,
        access,
        doc,
    );
    ctx.add_member_to_container(container_idx, sym);
}

fn handle_assigned_member_field(
    ctx: &mut LuaContext<'_>,
    stmt: Node<'_>,
    lhs: Node<'_>,
    rhs: Node<'_>,
    table_name: &str,
    member_name: &str,
    doc: Option<&DocBlock>,
) {
    let access = doc.and_then(|d| d.access).unwrap_or(Access::Public);
    if !ctx.is_access_allowed(access) {
        return;
    }
    let start_line = ctx.line_of(stmt.start_byte());
    let container_idx = resolve_or_create_table_container(ctx, table_name, start_line);
    let parent_qname = ctx.containers[container_idx].symbol.qualified_name.clone();
    let qname = qualify(&parent_qname, member_name);
    let sig = build_field_signature(ctx, ctx.node_text(lhs), rhs);
    let ty = doc.and_then(|d| d.type_annotation.clone());
    let sym = build_field_symbol(ctx, member_name, &qname, sig, start_line, access, ty, doc);
    ctx.add_member_to_container(container_idx, sym);
}

fn resolve_or_create_table_container(
    ctx: &mut LuaContext<'_>,
    table_name: &str,
    line: u32,
) -> usize {
    if let Some(&idx) = ctx.var_to_container.get(table_name) {
        return idx;
    }
    // Check if `table_name` is a dotted path rooted at a known returned table (`M.sub`).
    let qname = if let Some((root, rest)) = table_name.split_once('.') {
        if let Some(&root_idx) = ctx.var_to_container.get(root) {
            qualify(&ctx.containers[root_idx].symbol.qualified_name, rest)
        } else {
            ctx.qualify_in_file(table_name)
        }
    } else {
        ctx.qualify_in_file(table_name)
    };
    let sym = Symbol {
        id: qname.clone(),
        kind: SymbolKind::Module,
        kind_label: None,
        name: short_name(&qname).to_string(),
        qualified_name: qname,
        language: "lua".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location_line(line),
        signature: format!("{table_name} = {{}}"),
        comment: String::new(),
        audience: ctx.audience.to_string(),
        access: Access::Public,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters: Vec::new(),
        return_type: None,
        bases: Vec::new(),
        deprecated: None,
        members: Vec::new(),
    };
    let idx = ctx.containers.len();
    ctx.containers.push(Container {
        symbol: sym,
        is_file_module: false,
        is_returned: false,
        explicit: false,
    });
    ctx.var_to_container.insert(table_name.to_string(), idx);
    idx
}

fn extract_table_constructor_members(
    ctx: &mut LuaContext<'_>,
    container_idx: usize,
    table_node: Node<'_>,
) {
    let parent_qname = ctx.containers[container_idx].symbol.qualified_name.clone();
    let mut cursor = table_node.walk();
    for field in table_node.children(&mut cursor) {
        if field.kind() != "field" {
            continue;
        }
        let Some(name_node) = field.child_by_field_name("name") else {
            continue;
        };
        let Some(val_node) = field.child_by_field_name("value") else {
            continue;
        };
        let is_bracketed = field.child(0).is_some_and(|c| c.kind() == "[");
        let member_name = if is_bracketed {
            if name_node.kind() != "string" {
                continue;
            }
            match extract_string_literal(ctx.text, name_node) {
                Some(s) if !s.is_empty() => s,
                _ => continue,
            }
        } else {
            let text = ctx.node_text(name_node).trim();
            if text.is_empty() {
                continue;
            }
            text.to_string()
        };

        let start_line = ctx.line_of(field.start_byte());
        let doc = ctx.take_doc_above(start_line);
        let access = doc
            .as_ref()
            .and_then(|d| d.access)
            .unwrap_or(Access::Public);
        if !ctx.is_access_allowed(access) {
            continue;
        }

        let qname = qualify(&parent_qname, &member_name);
        if val_node.kind() == "function_definition" {
            let sig = build_func_def_signature(ctx, field.start_byte(), val_node, doc.as_ref());
            let sym = build_function_symbol(
                ctx,
                &member_name,
                &qname,
                SymbolKind::Function,
                val_node.child_by_field_name("parameters"),
                sig,
                start_line,
                access,
                doc.as_ref(),
            );
            ctx.add_member_to_container(container_idx, sym);
        } else {
            let lhs_end = field
                .child_by_field_name("operator")
                .map_or(name_node.end_byte(), |op| op.start_byte());
            let lhs_text = ctx.slice(field.start_byte(), lhs_end).trim();
            let sig = build_field_signature(ctx, lhs_text, val_node);
            let ty = doc.as_ref().and_then(|d| d.type_annotation.clone());
            let sym = build_field_symbol(
                ctx,
                &member_name,
                &qname,
                sig,
                start_line,
                access,
                ty,
                doc.as_ref(),
            );
            ctx.add_member_to_container(container_idx, sym);
        }
    }
}

fn add_doc_fields_to_container(
    ctx: &mut LuaContext<'_>,
    container_idx: usize,
    fields: &[DocField],
) {
    let parent_qname = ctx.containers[container_idx].symbol.qualified_name.clone();
    for f in fields {
        if !ctx.is_access_allowed(f.access) {
            continue;
        }
        let qname = qualify(&parent_qname, &f.name);
        let sym = Symbol {
            id: qname.clone(),
            kind: SymbolKind::Field,
            kind_label: None,
            name: f.name.clone(),
            qualified_name: qname,
            language: "lua".to_string(),
            module: ctx.module.to_string(),
            header: ctx.header.to_string(),
            source: ctx.location_line(f.line),
            signature: format!("{}: {}", f.name, f.ty),
            comment: f.description.clone(),
            audience: ctx.audience.to_string(),
            access: f.access,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: Some(f.ty.clone()),
            bases: Vec::new(),
            deprecated: None,
            members: Vec::new(),
        };
        ctx.add_member_to_container(container_idx, sym);
    }
}

fn extract_standalone_class_shapes(ctx: &mut LuaContext<'_>) {
    let unconsumed: Vec<usize> = (0..ctx.comments.blocks.len())
        .filter(|i| !ctx.consumed_blocks.contains(i))
        .collect();

    for idx in unconsumed {
        let block = &ctx.comments.blocks[idx];
        if block.parsed.class.is_none() {
            continue;
        }
        // A single contiguous comment block might declare multiple back-to-back `---@class` shapes.
        for sub in split_class_shapes(block, &ctx.config.lua.comment_skip) {
            let Some(class_info) = sub.class.as_ref() else {
                continue;
            };
            let access = sub.access.unwrap_or(Access::Public);
            if !ctx.is_access_allowed(access) {
                continue;
            }
            let qname = ctx.qualify_in_file(&class_info.name);
            let sig = if class_info.bases.is_empty() {
                format!("---@class {}", class_info.name)
            } else {
                format!(
                    "---@class {} : {}",
                    class_info.name,
                    class_info.bases.join(", ")
                )
            };
            let mut members = Vec::new();
            for f in &sub.fields {
                if !ctx.is_access_allowed(f.access) {
                    continue;
                }
                let fqname = qualify(&qname, &f.name);
                members.push(Symbol {
                    id: fqname.clone(),
                    kind: SymbolKind::Field,
                    kind_label: None,
                    name: f.name.clone(),
                    qualified_name: fqname,
                    language: "lua".to_string(),
                    module: ctx.module.to_string(),
                    header: ctx.header.to_string(),
                    source: ctx.location_line(f.line),
                    signature: format!("{}: {}", f.name, f.ty),
                    comment: f.description.clone(),
                    audience: ctx.audience.to_string(),
                    access: f.access,
                    is_definition: true,
                    enclosing_type: String::new(),
                    template_parameters: Vec::new(),
                    parameters: Vec::new(),
                    return_type: Some(f.ty.clone()),
                    bases: Vec::new(),
                    deprecated: None,
                    members: Vec::new(),
                });
            }
            ctx.extra_symbols.push(Symbol {
                id: qname.clone(),
                kind: SymbolKind::Class,
                kind_label: None,
                name: short_name(&qname).to_string(),
                qualified_name: qname,
                language: "lua".to_string(),
                module: ctx.module.to_string(),
                header: ctx.header.to_string(),
                source: ctx.location_line(class_info.line),
                signature: sig,
                comment: sub.format_comment(),
                audience: ctx.audience.to_string(),
                access,
                is_definition: true,
                enclosing_type: String::new(),
                template_parameters: Vec::new(),
                parameters: Vec::new(),
                return_type: None,
                bases: class_info.bases.clone(),
                deprecated: sub.deprecated.clone(),
                members,
            });
        }
    }
}

fn collect_file_top_comment(ctx: &LuaContext<'_>, first_stmt_line: u32) -> String {
    let mut parts = Vec::new();
    for (idx, block) in ctx.comments.blocks.iter().enumerate() {
        if block.start_line >= first_stmt_line {
            break;
        }
        if ctx.consumed_blocks.contains(&idx) {
            continue;
        }
        // Standalone `---@class` shapes are their own symbols, not module comments.
        if block.parsed.class.is_some() {
            continue;
        }
        let text = block.parsed.format_comment();
        if !text.is_empty() {
            parts.push(text);
        }
    }
    parts.join("\n\n")
}

// ---------------------------------------------------------------------------
// Symbol builders
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn build_function_symbol(
    ctx: &LuaContext<'_>,
    name: &str,
    qualified_name: &str,
    kind: SymbolKind,
    params_node: Option<Node<'_>>,
    signature: String,
    line: u32,
    access: Access,
    doc: Option<&DocBlock>,
) -> Symbol {
    let (parameters, id_types) = extract_parameters(ctx, params_node, doc);
    let id = format!("{qualified_name}({})", id_types.join(", "));
    let return_type = doc.and_then(|d| {
        let tys: Vec<&str> = d
            .returns
            .iter()
            .filter_map(|r| r.ty.as_deref())
            .filter(|t| !t.is_empty())
            .collect();
        if tys.is_empty() {
            None
        } else {
            Some(tys.join(", "))
        }
    });
    let comment = doc.map(DocBlock::format_comment).unwrap_or_default();
    let deprecated = doc.and_then(|d| d.deprecated.clone());

    Symbol {
        id,
        kind,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qualified_name.to_string(),
        language: "lua".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location_line(line),
        signature,
        comment,
        audience: ctx.audience.to_string(),
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters,
        return_type,
        bases: Vec::new(),
        deprecated,
        members: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_field_symbol(
    ctx: &LuaContext<'_>,
    name: &str,
    qualified_name: &str,
    signature: String,
    line: u32,
    access: Access,
    return_type: Option<String>,
    doc: Option<&DocBlock>,
) -> Symbol {
    let comment = doc.map(DocBlock::format_comment).unwrap_or_default();
    let deprecated = doc.and_then(|d| d.deprecated.clone());

    Symbol {
        id: qualified_name.to_string(),
        kind: SymbolKind::Field,
        kind_label: None,
        name: name.to_string(),
        qualified_name: qualified_name.to_string(),
        language: "lua".to_string(),
        module: ctx.module.to_string(),
        header: ctx.header.to_string(),
        source: ctx.location_line(line),
        signature,
        comment,
        audience: ctx.audience.to_string(),
        access,
        is_definition: true,
        enclosing_type: String::new(),
        template_parameters: Vec::new(),
        parameters: Vec::new(),
        return_type,
        bases: Vec::new(),
        deprecated,
        members: Vec::new(),
    }
}

fn extract_parameters(
    ctx: &LuaContext<'_>,
    params_node: Option<Node<'_>>,
    doc: Option<&DocBlock>,
) -> (Vec<Parameter>, Vec<String>) {
    let mut params = Vec::new();
    let mut id_types = Vec::new();
    let Some(pnode) = params_node else {
        return (params, id_types);
    };

    let mut annotated_types: HashMap<&str, &str> = HashMap::new();
    if let Some(d) = doc {
        for p in &d.params {
            if let Some(ref ty) = p.ty {
                if !ty.is_empty() {
                    annotated_types
                        .entry(p.name.as_str())
                        .or_insert(ty.as_str());
                }
            }
        }
    }

    let mut cursor = pnode.walk();
    for child in pnode.children(&mut cursor) {
        match child.kind() {
            "identifier" => {
                let pname = ctx.node_text(child).trim().to_string();
                if pname.is_empty() {
                    continue;
                }
                let ty = annotated_types
                    .get(pname.as_str())
                    .map(|t| normalize_type_spacing(t))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "_".to_string());
                id_types.push(ty.clone());
                params.push(Parameter {
                    name: pname,
                    ty,
                    default: None,
                });
            }
            "vararg_expression" => {
                // Rule 5: `...` for varargs in the stable id.
                id_types.push("...".to_string());
                params.push(Parameter {
                    name: "...".to_string(),
                    ty: "...".to_string(),
                    default: None,
                });
            }
            _ => {}
        }
    }
    (params, id_types)
}

fn build_func_decl_signature(
    ctx: &LuaContext<'_>,
    stmt: Node<'_>,
    params_node: Option<Node<'_>>,
    doc: Option<&DocBlock>,
) -> String {
    let end = params_node.map_or(stmt.end_byte(), |p| p.end_byte());
    let mut sig = ctx.slice(stmt.start_byte(), end).trim_end().to_string();
    append_overloads(&mut sig, doc);
    sig
}

fn build_func_def_signature(
    ctx: &LuaContext<'_>,
    start_byte: usize,
    func_def: Node<'_>,
    doc: Option<&DocBlock>,
) -> String {
    let end = func_def
        .child_by_field_name("parameters")
        .map_or(func_def.end_byte(), |p| p.end_byte());
    let mut sig = ctx.slice(start_byte, end).trim_end().to_string();
    append_overloads(&mut sig, doc);
    sig
}

fn append_overloads(sig: &mut String, doc: Option<&DocBlock>) {
    if let Some(d) = doc {
        for ov in &d.overloads {
            sig.push('\n');
            sig.push_str("---@overload ");
            sig.push_str(ov);
        }
    }
}

fn build_field_signature(ctx: &LuaContext<'_>, lhs_text: &str, rhs: Node<'_>) -> String {
    let lhs = lhs_text.trim();
    let rhs_text = ctx.node_text(rhs).trim();
    if rhs.kind() == "table_constructor" && rhs_text.contains('\n') {
        return format!("{lhs} = {{ ... }}");
    }
    if rhs_text.lines().count() > 4 {
        let first_line = rhs_text.lines().next().unwrap_or("").trim_end();
        return format!("{lhs} = {first_line} ...");
    }
    format!("{lhs} = {rhs_text}")
}

// ---------------------------------------------------------------------------
// AST helpers
// ---------------------------------------------------------------------------

fn assignment_pairs(assign: Node<'_>) -> Vec<(Node<'_>, Option<Node<'_>>)> {
    let mut cursor = assign.walk();
    let mut var_list = None;
    let mut expr_list = None;
    for child in assign.children(&mut cursor) {
        match child.kind() {
            "variable_list" => var_list = Some(child),
            "expression_list" => expr_list = Some(child),
            _ => {}
        }
    }
    let Some(vl) = var_list else {
        return Vec::new();
    };
    let mut vars = Vec::new();
    let mut vc = vl.walk();
    for c in vl.children(&mut vc) {
        if c.is_named() && c.kind() != "attribute" {
            vars.push(c);
        }
    }
    let mut exprs = Vec::new();
    if let Some(el) = expr_list {
        let mut ec = el.walk();
        for c in el.children(&mut ec) {
            if c.is_named() {
                exprs.push(c);
            }
        }
    }
    vars.into_iter()
        .enumerate()
        .map(|(i, v)| (v, exprs.get(i).copied()))
        .collect()
}

fn split_table_member_name(ctx: &LuaContext<'_>, node: Node<'_>) -> Option<(String, String)> {
    match node.kind() {
        "dot_index_expression" => {
            let table = node.child_by_field_name("table")?;
            let field = node.child_by_field_name("field")?;
            let table_path = extract_table_path(ctx, table)?;
            let member = ctx.node_text(field).trim().to_string();
            if member.is_empty() {
                None
            } else {
                Some((table_path, member))
            }
        }
        "method_index_expression" => {
            let table = node.child_by_field_name("table")?;
            let method = node.child_by_field_name("method")?;
            let table_path = extract_table_path(ctx, table)?;
            let member = ctx.node_text(method).trim().to_string();
            if member.is_empty() {
                None
            } else {
                Some((table_path, member))
            }
        }
        "bracket_index_expression" => {
            let table = node.child_by_field_name("table")?;
            let field = node.child_by_field_name("field")?;
            if field.kind() != "string" {
                return None;
            }
            let table_path = extract_table_path(ctx, table)?;
            let member = extract_string_literal(ctx.text, field)?;
            if member.is_empty() {
                None
            } else {
                Some((table_path, member))
            }
        }
        _ => None,
    }
}

fn extract_table_path(ctx: &LuaContext<'_>, node: Node<'_>) -> Option<String> {
    match node.kind() {
        "identifier" => {
            let s = ctx.node_text(node).trim();
            (!s.is_empty()).then(|| s.to_string())
        }
        "dot_index_expression" => {
            let parent = extract_table_path(ctx, node.child_by_field_name("table")?)?;
            let field = ctx.node_text(node.child_by_field_name("field")?).trim();
            if field.is_empty() {
                None
            } else {
                Some(format!("{parent}.{field}"))
            }
        }
        _ => None,
    }
}

fn is_setmetatable_call(ctx: &LuaContext<'_>, node: Node<'_>) -> bool {
    if node.kind() != "function_call" {
        return false;
    }
    node.child_by_field_name("name")
        .is_some_and(|n| ctx.node_text(n).trim() == "setmetatable")
}

fn table_constructor_has_function(tbl: Node<'_>) -> bool {
    let mut cursor = tbl.walk();
    for field in tbl.children(&mut cursor) {
        if field.kind() == "field"
            && field
                .child_by_field_name("value")
                .is_some_and(|v| v.kind() == "function_definition")
        {
            return true;
        }
    }
    false
}

/// Extracts the string value of a Lua string literal node (`"..."`, `'...'`, `[[...]]`, `[=[...]=]`).
fn extract_string_literal(source: &str, node: Node<'_>) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let raw = safe_slice(source, node.start_byte(), node.end_byte());
    if raw.len() < 2 {
        return None;
    }
    if raw.starts_with('"') && raw.ends_with('"') {
        return Some(unescape_lua_string(&raw[1..raw.len() - 1]));
    }
    if raw.starts_with('\'') && raw.ends_with('\'') {
        return Some(unescape_lua_string(&raw[1..raw.len() - 1]));
    }
    if let Some(after) = raw.strip_prefix('[') {
        let eq_count = after.bytes().take_while(|&b| b == b'=').count();
        if after.as_bytes().get(eq_count) == Some(&b'[') {
            let content_start = 1 + eq_count + 1;
            let close = format!("]{}]", "=".repeat(eq_count));
            if raw.ends_with(&close) && raw.len() >= content_start + close.len() {
                let inner = &raw[content_start..raw.len() - close.len()];
                // Lua strips a single immediately following newline in long bracket strings.
                let inner = inner.strip_prefix('\n').unwrap_or(inner);
                return Some(inner.to_string());
            }
        }
    }
    None
}

fn unescape_lua_string(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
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
// `require(...)` import collector (Rule 8)
// ---------------------------------------------------------------------------

fn collect_requires(source: &str, root: Node<'_>, call_query: &Query) -> Vec<RawImport> {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(call_query, root, source.as_bytes());
    let mut imports = Vec::new();
    while let Some(m) = matches.next() {
        for cap in m.captures() {
            let call = cap.node;
            let Some(name_node) = call.child_by_field_name("name") else {
                continue;
            };
            if name_node.kind() != "identifier"
                || safe_slice(source, name_node.start_byte(), name_node.end_byte()) != "require"
            {
                continue;
            }
            let Some(args_node) = call.child_by_field_name("arguments") else {
                continue;
            };
            let mut ac = args_node.walk();
            let named_args: Vec<Node<'_>> = args_node
                .children(&mut ac)
                .filter(|c| c.is_named())
                .collect();
            if named_args.len() != 1 {
                continue;
            }
            let mut arg = named_args[0];
            while arg.kind() == "parenthesized_expression" {
                let next = {
                    let mut pc = arg.walk();
                    let found = arg.children(&mut pc).find(|c| c.is_named());
                    found
                };
                match next {
                    Some(inner) => arg = inner,
                    None => break,
                }
            }
            if arg.kind() != "string" {
                continue;
            }
            if let Some(target) = extract_string_literal(source, arg) {
                if !target.is_empty() {
                    imports.push(RawImport {
                        target,
                        is_system: false,
                    });
                }
            }
        }
    }
    imports
}

// ---------------------------------------------------------------------------
// Comments & LuaLS / LDoc annotation parser (Rules 4, 5, 6, 7)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ClassAnnotation {
    name: String,
    bases: Vec<String>,
    line: u32,
}

#[derive(Debug, Clone)]
struct DocField {
    name: String,
    ty: String,
    access: Access,
    description: String,
    line: u32,
}

#[derive(Debug, Clone)]
struct DocParam {
    name: String,
    ty: Option<String>,
    description: String,
}

#[derive(Debug, Clone)]
struct DocReturn {
    ty: Option<String>,
    description: String,
}

#[derive(Debug, Clone, Default)]
struct DocBlock {
    prose_lines: Vec<String>,
    is_meta: bool,
    class: Option<ClassAnnotation>,
    fields: Vec<DocField>,
    params: Vec<DocParam>,
    returns: Vec<DocReturn>,
    overloads: Vec<String>,
    access: Option<Access>,
    deprecated: Option<String>,
    type_annotation: Option<String>,
}

impl DocBlock {
    fn format_comment(&self) -> String {
        let prose = clean_prose_lines(&self.prose_lines);
        let mut param_lines = Vec::new();
        for p in &self.params {
            if !p.description.is_empty() {
                param_lines.push(format!("- {}: {}", p.name, p.description));
            }
        }
        let mut return_lines = Vec::new();
        for r in &self.returns {
            if !r.description.is_empty() {
                return_lines.push(format!("Returns: {}", r.description));
            }
        }

        let mut sections = Vec::new();
        if !prose.is_empty() {
            sections.push(prose);
        }
        if !param_lines.is_empty() {
            sections.push(param_lines.join("\n"));
        }
        if !return_lines.is_empty() {
            sections.push(return_lines.join("\n"));
        }
        sections.join("\n\n")
    }
}

#[derive(Debug, Clone)]
struct RawCommentLine {
    line_num: u32,
    raw_text: String,
    is_block: bool,
}

struct CommentBlock {
    start_line: u32,
    end_line: u32,
    raw_lines: Vec<RawCommentLine>,
    parsed: DocBlock,
}

struct LuaComments {
    line_starts: Vec<usize>,
    blocks: Vec<CommentBlock>,
    is_meta: bool,
}

impl LuaComments {
    fn new(source: &str, root: Node<'_>, query: &Query, comment_skip: &[String]) -> Self {
        let line_starts = compute_line_starts(source);
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, root, source.as_bytes());

        struct Item {
            start_line: u32,
            end_line: u32,
            raw_lines: Vec<RawCommentLine>,
        }

        let mut standalone_items: Vec<Item> = Vec::new();
        let mut seen_bytes: HashSet<usize> = HashSet::new();

        while let Some(m) = matches.next() {
            for cap in m.captures() {
                let node = cap.node;
                if !seen_bytes.insert(node.start_byte()) {
                    continue;
                }
                let start_line = line_number_from_starts(&line_starts, node.start_byte());
                let end_byte = node.end_byte().saturating_sub(1).max(node.start_byte());
                let end_line = line_number_from_starts(&line_starts, end_byte);

                // Standalone only: ignore trailing inline comments on a line with code before them.
                let line_start_byte = line_starts[(start_line as usize).saturating_sub(1)];
                let before = safe_slice(source, line_start_byte, node.start_byte());
                if !before.bytes().all(|b| b == b' ' || b == b'\t') {
                    continue;
                }

                let text = safe_slice(source, node.start_byte(), node.end_byte());
                let raw_lines = split_comment_node_lines(text, start_line);
                standalone_items.push(Item {
                    start_line,
                    end_line,
                    raw_lines,
                });
            }
        }

        standalone_items.sort_by_key(|it| it.start_line);

        // Merge contiguous standalone comments into blocks (no blank line between them).
        let mut blocks: Vec<CommentBlock> = Vec::new();
        for item in standalone_items {
            let joins = blocks
                .last()
                .is_some_and(|prev| item.start_line == prev.end_line + 1);
            if joins {
                let prev = blocks.last_mut().unwrap();
                prev.end_line = item.end_line;
                prev.raw_lines.extend(item.raw_lines);
            } else {
                blocks.push(CommentBlock {
                    start_line: item.start_line,
                    end_line: item.end_line,
                    raw_lines: item.raw_lines,
                    parsed: DocBlock::default(),
                });
            }
        }

        let mut is_meta = false;
        for block in &mut blocks {
            block.parsed = parse_comment_lines(&block.raw_lines, comment_skip);
            if block.parsed.is_meta {
                is_meta = true;
            }
        }

        Self {
            line_starts,
            blocks,
            is_meta,
        }
    }

    fn line_number(&self, byte_offset: usize) -> u32 {
        line_number_from_starts(&self.line_starts, byte_offset)
    }

    fn block_ending_before(&self, start_line: u32) -> Option<usize> {
        if start_line <= 1 {
            return None;
        }
        let target = start_line - 1;
        self.blocks.iter().position(|b| b.end_line == target)
    }
}

fn split_comment_node_lines(text: &str, start_line: u32) -> Vec<RawCommentLine> {
    if let Some(after_dd) = text.strip_prefix("--[") {
        let eq_count = after_dd.bytes().take_while(|&b| b == b'=').count();
        if after_dd.as_bytes().get(eq_count) == Some(&b'[') {
            let open_len = 3 + eq_count + 1;
            let close = format!("]{}]", "=".repeat(eq_count));
            let inner = if text.ends_with(&close) && text.len() >= open_len + close.len() {
                &text[open_len..text.len() - close.len()]
            } else {
                &text[open_len.min(text.len())..]
            };
            return inner
                .split('\n')
                .enumerate()
                .map(|(i, l)| RawCommentLine {
                    line_num: start_line + i as u32,
                    raw_text: l.to_string(),
                    is_block: true,
                })
                .collect();
        }
    }
    vec![RawCommentLine {
        line_num: start_line,
        raw_text: text.to_string(),
        is_block: false,
    }]
}

fn split_class_shapes(block: &CommentBlock, comment_skip: &[String]) -> Vec<DocBlock> {
    let mut chunks: Vec<Vec<RawCommentLine>> = Vec::new();
    let mut current: Vec<RawCommentLine> = Vec::new();
    let mut has_class = false;

    for rl in &block.raw_lines {
        let is_class_line = is_class_annotation_line(rl);
        if is_class_line && has_class {
            chunks.push(std::mem::take(&mut current));
        }
        if is_class_line {
            has_class = true;
        }
        current.push(rl.clone());
    }
    if !current.is_empty() {
        chunks.push(current);
    }

    chunks
        .into_iter()
        .map(|lines| parse_comment_lines(&lines, comment_skip))
        .collect()
}

fn is_class_annotation_line(rl: &RawCommentLine) -> bool {
    if rl.is_block {
        return false;
    }
    let after_dd = rl.raw_text.strip_prefix("--").unwrap_or(&rl.raw_text);
    if let Some(tag) = after_dd.strip_prefix("-@") {
        return starts_with_tag(tag, "class");
    }
    if let Some(rest) = after_dd.strip_prefix('-') {
        let trimmed = rest.trim_start();
        if let Some(tag) = trimmed.strip_prefix('@') {
            return starts_with_tag(tag, "class");
        }
    }
    false
}

fn parse_comment_lines(lines: &[RawCommentLine], comment_skip: &[String]) -> DocBlock {
    let mut doc = DocBlock::default();
    let mut in_ldoc = false;

    for rl in lines {
        if rl.is_block {
            let trimmed_start = rl.raw_text.trim_start();
            if should_skip_comment_line(trimmed_start, comment_skip) {
                continue;
            }
            doc.prose_lines.push(rl.raw_text.trim_end().to_string());
            continue;
        }

        let after_dd = rl.raw_text.strip_prefix("--").unwrap_or(&rl.raw_text);

        // LuaLS annotation: `---@<tag>...` (no space between `---` and `@`)
        if let Some(tag_rest) = after_dd.strip_prefix("-@") {
            in_ldoc = true;
            parse_luals_tag(&mut doc, tag_rest.trim_end(), rl.line_num);
            continue;
        }

        // Check `---` doc comment line (not `----` separator)
        let (is_triple, body) = if let Some(rest) = after_dd.strip_prefix('-') {
            if !rest.starts_with('-') {
                (true, rest)
            } else {
                (false, after_dd)
            }
        } else {
            (false, after_dd)
        };

        if is_triple {
            in_ldoc = true;
        }

        // LDoc tags after `---` (or `--` continuation lines inside a `---` block)
        if in_ldoc {
            let trimmed = body.trim_start();
            if let Some(tag_rest) = trimmed.strip_prefix('@') {
                if parse_ldoc_tag(&mut doc, tag_rest.trim_end(), rl.line_num) {
                    continue;
                }
            }
        }

        let check = body.trim_start();
        if should_skip_comment_line(check, comment_skip) {
            continue;
        }
        doc.prose_lines.push(body.trim_end().to_string());
    }

    doc
}

fn should_skip_comment_line(trimmed_start: &str, comment_skip: &[String]) -> bool {
    comment_skip
        .iter()
        .any(|p| !p.is_empty() && trimmed_start.starts_with(p.as_str()))
}

fn starts_with_tag(s: &str, tag: &str) -> bool {
    let Some(rest) = s.strip_prefix(tag) else {
        return false;
    };
    rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '(' || c == ':')
}

fn split_tag_head(s: &str) -> (&str, &str) {
    let end = s
        .find(|c: char| c.is_whitespace() || c == '(')
        .unwrap_or(s.len());
    (&s[..end], s[end..].trim())
}

fn parse_luals_tag(doc: &mut DocBlock, tag_line: &str, line_num: u32) {
    let (tag, rest) = split_tag_head(tag_line);
    match tag {
        "meta" => {
            doc.is_meta = true;
        }
        "class" => {
            if let Some(cls) = parse_class_tag(rest, line_num) {
                doc.class = Some(cls);
            }
        }
        "field" => {
            if let Some(field) = parse_field_tag(rest, line_num) {
                doc.fields.push(field);
            }
        }
        "param" => {
            if let Some(p) = parse_luals_param_tag(rest) {
                doc.params.push(p);
            }
        }
        "tparam" => {
            if let Some(p) = parse_ldoc_tparam_tag(rest) {
                doc.params.push(p);
            }
        }
        "return" => {
            if let Some(r) = parse_luals_return_tag(rest) {
                doc.returns.push(r);
            }
        }
        "treturn" => {
            if let Some(r) = parse_ldoc_treturn_tag(rest) {
                doc.returns.push(r);
            }
        }
        "overload" => {
            let ov = rest.trim();
            if !ov.is_empty() {
                doc.overloads.push(ov.to_string());
            }
        }
        "deprecated" => {
            doc.deprecated = Some(strip_leading_comment_sep(rest).to_string());
        }
        "private" => {
            doc.access = Some(Access::Private);
        }
        "protected" => {
            doc.access = Some(Access::Protected);
        }
        "package" => {
            doc.access = Some(Access::Internal);
        }
        "public" => {
            doc.access = Some(Access::Public);
        }
        "type" => {
            let (ty, _) = split_lua_type_and_desc(rest);
            if !ty.is_empty() {
                doc.type_annotation = Some(ty);
            }
        }
        // Known LuaLS tags that produce no prose output.
        _ => {}
    }
}

fn parse_ldoc_tag(doc: &mut DocBlock, tag_line: &str, line_num: u32) -> bool {
    let (tag, rest) = split_tag_head(tag_line);
    match tag {
        "tparam" => {
            if let Some(p) = parse_ldoc_tparam_tag(rest) {
                doc.params.push(p);
            }
            true
        }
        "param" => {
            if let Some(p) = parse_ldoc_param_tag(rest) {
                doc.params.push(p);
            }
            true
        }
        "treturn" => {
            if let Some(r) = parse_ldoc_treturn_tag(rest) {
                doc.returns.push(r);
            }
            true
        }
        "return" => {
            let desc = strip_leading_comment_sep(rest);
            if !desc.is_empty() {
                doc.returns.push(DocReturn {
                    ty: None,
                    description: desc.to_string(),
                });
            }
            true
        }
        "deprecated" => {
            doc.deprecated = Some(strip_leading_comment_sep(rest).to_string());
            true
        }
        "class" => {
            if let Some(cls) = parse_class_tag(rest, line_num) {
                doc.class = Some(cls);
            }
            true
        }
        "field" => {
            if let Some(field) = parse_field_tag(rest, line_num) {
                doc.fields.push(field);
            }
            true
        }
        "private" => {
            doc.access = Some(Access::Private);
            true
        }
        "protected" => {
            doc.access = Some(Access::Protected);
            true
        }
        "package" => {
            doc.access = Some(Access::Internal);
            true
        }
        "public" => {
            doc.access = Some(Access::Public);
            true
        }
        "overload" => {
            let ov = rest.trim();
            if !ov.is_empty() {
                doc.overloads.push(ov.to_string());
            }
            true
        }
        _ => false,
    }
}

fn parse_class_tag(rest: &str, line: u32) -> Option<ClassAnnotation> {
    let mut s = rest.trim();
    // Optional LuaLS modifier like `(exact)` or `(partial)`.
    if s.starts_with('(') {
        if let Some(close) = s.find(')') {
            s = s[close + 1..].trim_start();
        }
    }
    if s.is_empty() {
        return None;
    }
    // Strip trailing `# comment` if present.
    if let Some(hash) = s.find(" #") {
        s = s[..hash].trim_end();
    }
    let (name_part, bases_part) = match s.split_once(':') {
        Some((n, b)) => (n.trim(), Some(b.trim())),
        None => (s, None),
    };
    let name = name_part.split_whitespace().next()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let bases = match bases_part {
        Some(b) => b
            .split(',')
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect(),
        None => Vec::new(),
    };
    Some(ClassAnnotation { name, bases, line })
}

fn parse_field_tag(rest: &str, line: u32) -> Option<DocField> {
    let mut s = rest.trim();
    if s.is_empty() {
        return None;
    }
    let mut access = Access::Public;
    if let Some((first, after)) = split_first_word(s) {
        match first {
            "public" => {
                access = Access::Public;
                s = after;
            }
            "protected" => {
                access = Access::Protected;
                s = after;
            }
            "private" => {
                access = Access::Private;
                s = after;
            }
            "package" => {
                access = Access::Internal;
                s = after;
            }
            _ => {}
        }
    }
    let (raw_name, after_name) = if s.starts_with('[') {
        // Bracketed field name like `["foo"] string desc` or `[integer] string`
        let close = s.find(']')?;
        let inside = s[1..close].trim();
        let unquoted = strip_quotes(inside)?;
        let rest_after = s[close + 1..].trim_start();
        (unquoted.to_string(), rest_after)
    } else {
        let (tok, after) = split_first_word(s)?;
        (tok.to_string(), after)
    };
    let (name, is_optional) = match raw_name.strip_suffix('?') {
        Some(n) => (n.to_string(), true),
        None => (raw_name, false),
    };
    if name.is_empty() {
        return None;
    }
    let (mut ty, desc) = split_lua_type_and_desc(after_name);
    if ty.is_empty() {
        ty = "any".to_string();
    } else if is_optional && !ty.ends_with('?') && !ty.contains("nil") {
        ty.push('?');
    }
    Some(DocField {
        name,
        ty,
        access,
        description: strip_leading_comment_sep(&desc).to_string(),
        line,
    })
}

fn parse_luals_param_tag(rest: &str) -> Option<DocParam> {
    let (raw_name, after_name) = split_first_word(rest.trim())?;
    let name = raw_name.strip_suffix('?').unwrap_or(raw_name).to_string();
    if name.is_empty() {
        return None;
    }
    if after_name.is_empty() {
        return Some(DocParam {
            name,
            ty: None,
            description: String::new(),
        });
    }
    let (ty, desc) = split_lua_type_and_desc(after_name);
    Some(DocParam {
        name,
        ty: (!ty.is_empty()).then_some(ty),
        description: strip_leading_comment_sep(&desc).to_string(),
    })
}

fn parse_ldoc_tparam_tag(rest: &str) -> Option<DocParam> {
    let s = rest.trim();
    if s.is_empty() {
        return None;
    }
    let (ty, after_ty) = split_lua_type_and_desc(s);
    let (raw_name, desc) = split_first_word(&after_ty)?;
    let name = raw_name.strip_suffix('?').unwrap_or(raw_name).to_string();
    if name.is_empty() {
        return None;
    }
    Some(DocParam {
        name,
        ty: (!ty.is_empty()).then_some(ty),
        description: strip_leading_comment_sep(desc).to_string(),
    })
}

fn parse_ldoc_param_tag(rest: &str) -> Option<DocParam> {
    let (raw_name, desc) = split_first_word(rest.trim())?;
    let name = raw_name.strip_suffix('?').unwrap_or(raw_name).to_string();
    if name.is_empty() {
        return None;
    }
    Some(DocParam {
        name,
        ty: None,
        description: strip_leading_comment_sep(desc).to_string(),
    })
}

fn parse_luals_return_tag(rest: &str) -> Option<DocReturn> {
    let s = rest.trim();
    if s.is_empty() {
        return None;
    }
    let (ty, after_ty) = split_lua_type_and_desc(s);
    let after_ty = after_ty.trim();
    let description = if after_ty.is_empty() {
        String::new()
    } else if let Some(hash_rest) = after_ty.strip_prefix('#') {
        hash_rest.trim().to_string()
    } else if let Some((before_hash, after_hash)) = after_ty.split_once('#') {
        let name = before_hash.trim();
        let desc = after_hash.trim();
        if name.is_empty() {
            desc.to_string()
        } else if desc.is_empty() {
            String::new()
        } else {
            format!("{name}: {desc}")
        }
    } else if is_single_lua_ident_or_vararg(after_ty) {
        // `---@return boolean found` or `---@return any ...`: return variable name only, no prose.
        String::new()
    } else {
        after_ty.to_string()
    };

    Some(DocReturn {
        ty: (!ty.is_empty()).then_some(ty),
        description,
    })
}

fn parse_ldoc_treturn_tag(rest: &str) -> Option<DocReturn> {
    let s = rest.trim();
    if s.is_empty() {
        return None;
    }
    let (ty, desc) = split_lua_type_and_desc(s);
    Some(DocReturn {
        ty: (!ty.is_empty()).then_some(ty),
        description: strip_leading_comment_sep(&desc).to_string(),
    })
}

fn is_single_lua_ident_or_vararg(s: &str) -> bool {
    if s == "..." {
        return true;
    }
    let s = s.strip_suffix('?').unwrap_or(s);
    if s.is_empty() {
        return false;
    }
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn strip_leading_comment_sep(s: &str) -> &str {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('#') {
        rest.trim()
    } else {
        s
    }
}

fn strip_quotes(s: &str) -> Option<&str> {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        Some(&s[1..s.len() - 1])
    } else {
        None
    }
}

fn split_first_word(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    Some((&s[..end], s[end..].trim_start()))
}

/// Splits a LuaLS type expression from any trailing description text.
/// Handles balanced `(...)`, `{...}`, `[...]`, `<...>`, string literals, union `|`,
/// and `fun(...): ReturnType` signatures.
fn split_lua_type_and_desc(input: &str) -> (String, String) {
    let s = input.trim_start();
    if s.is_empty() {
        return (String::new(), String::new());
    }
    let bytes = s.as_bytes();
    let mut pos = 0usize;

    loop {
        let start = pos;
        pos = scan_type_atom(s, bytes, pos);
        if pos == start {
            break;
        }
        let atom = &s[start..pos];
        let after_ws = skip_ws(bytes, pos);
        // Handle `fun(...): ReturnType` (with or without space before `:`)
        if atom.ends_with("):") {
            pos = after_ws;
            continue;
        }
        if atom.ends_with(')') && bytes.get(after_ws) == Some(&b':') {
            pos = skip_ws(bytes, after_ws + 1);
            continue;
        }
        // Handle union `T | U` (also `T|` followed by space)
        if atom.ends_with('|') {
            pos = after_ws;
            continue;
        }
        if bytes.get(after_ws) == Some(&b'|') {
            pos = skip_ws(bytes, after_ws + 1);
            continue;
        }
        // Handle comma-separated return types like `fun(): boolean, string`
        if atom.ends_with(',') {
            pos = after_ws;
            continue;
        }
        break;
    }

    let ty = s[..pos].trim().to_string();
    let desc = s[pos..].trim().to_string();
    (ty, desc)
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn scan_type_atom(s: &str, bytes: &[u8], mut i: usize) -> usize {
    let mut depth_paren = 0usize;
    let mut depth_brace = 0usize;
    let mut depth_bracket = 0usize;
    let mut depth_angle = 0usize;
    let mut in_quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                in_quote = Some(b);
                i += 1;
            }
            b'(' => {
                depth_paren += 1;
                i += 1;
            }
            b')' => {
                if depth_paren == 0 {
                    break;
                }
                depth_paren -= 1;
                i += 1;
            }
            b'{' => {
                depth_brace += 1;
                i += 1;
            }
            b'}' => {
                if depth_brace == 0 {
                    break;
                }
                depth_brace -= 1;
                i += 1;
            }
            b'[' => {
                depth_bracket += 1;
                i += 1;
            }
            b']' => {
                if depth_bracket == 0 {
                    break;
                }
                depth_bracket -= 1;
                i += 1;
            }
            b'<' => {
                depth_angle += 1;
                i += 1;
            }
            b'>' => {
                if depth_angle == 0 {
                    break;
                }
                depth_angle -= 1;
                i += 1;
            }
            c if c.is_ascii_whitespace()
                && depth_paren == 0
                && depth_brace == 0
                && depth_bracket == 0
                && depth_angle == 0 =>
            {
                break;
            }
            _ => {
                let ch = s[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
        }
    }
    i
}

fn clean_prose_lines(raw_lines: &[String]) -> String {
    // Drop separator-only lines (`----`, `==== Title ====`) and dedent common leading spaces.
    let mut lines: Vec<&str> = Vec::with_capacity(raw_lines.len());
    for line in raw_lines {
        let trimmed = line.trim();
        if is_separator_line(trimmed) {
            lines.push("");
        } else {
            lines.push(line.as_str());
        }
    }

    // Compute minimum leading indent (tabs count as 4 columns) across non-empty lines.
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| leading_columns(l))
        .min()
        .unwrap_or(0);

    let mut out: Vec<String> = Vec::new();
    let mut prev_blank = true;
    for line in lines {
        if line.trim().is_empty() {
            if !prev_blank {
                out.push(String::new());
                prev_blank = true;
            }
            continue;
        }
        let dedented = strip_leading_columns(line, min_indent).trim_end();
        out.push(dedented.to_string());
        prev_blank = false;
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }

    let joined = out.join("\n");
    if joined.chars().any(char::is_alphanumeric) {
        joined
    } else {
        String::new()
    }
}

fn is_separator_line(trimmed: &str) -> bool {
    if trimmed.len() < 4 {
        return false;
    }
    trimmed
        .chars()
        .all(|c| matches!(c, '-' | '=' | '*' | '_' | '~' | ' '))
}

fn leading_columns(s: &str) -> usize {
    let mut cols = 0usize;
    for b in s.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4,
            _ => break,
        }
    }
    cols
}

fn strip_leading_columns(s: &str, max_cols: usize) -> &str {
    let mut cols = 0usize;
    let mut idx = 0usize;
    for b in s.bytes() {
        if cols >= max_cols {
            break;
        }
        match b {
            b' ' => {
                cols += 1;
                idx += 1;
            }
            b'\t' => {
                cols += 4;
                idx += 1;
            }
            _ => break,
        }
    }
    &s[idx..]
}

// ---------------------------------------------------------------------------
// Utility helpers
// ---------------------------------------------------------------------------

fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

fn line_number_from_starts(line_starts: &[usize], byte_offset: usize) -> u32 {
    let idx = line_starts.partition_point(|&s| s <= byte_offset);
    idx.max(1) as u32
}

fn compute_file_scope(module: &str, header: &str) -> String {
    let norm = header.replace('\\', "/");
    let trimmed = norm.trim_start_matches('/');
    let without_ext = trimmed.strip_suffix(".lua").unwrap_or(trimmed);
    let dotted: String = without_ext
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(".");
    if module.is_empty() {
        dotted
    } else if dotted.is_empty() {
        module.to_string()
    } else {
        format!("{module}.{dotted}")
    }
}

fn short_name(qualified: &str) -> &str {
    qualified.rsplit('.').next().unwrap_or(qualified)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_str(
        text: &str,
        file_path: &str,
        header: &str,
        module: &str,
        config: &Config,
    ) -> ExtractResult {
        let mut ext = LuaExtractor::new().unwrap();
        let ctx = FileContext {
            text,
            file_path,
            header,
            module,
            default_audience: "public",
            forced_audience: None,
            config,
        };
        ext.extract(&ctx).unwrap()
    }

    #[test]
    fn splits_complex_lua_types_from_descriptions() {
        assert_eq!(
            split_lua_type_and_desc("integer The entity id"),
            ("integer".into(), "The entity id".into())
        );
        assert_eq!(
            split_lua_type_and_desc("fun(a: number, b: string): boolean Callback"),
            (
                "fun(a: number, b: string): boolean".into(),
                "Callback".into()
            )
        );
        assert_eq!(
            split_lua_type_and_desc("string | nil Optional label"),
            ("string | nil".into(), "Optional label".into())
        );
        assert_eq!(
            split_lua_type_and_desc("{ x: number, y: number } Position"),
            ("{ x: number, y: number }".into(), "Position".into())
        );
    }

    #[test]
    fn meta_class_uses_table_name_and_extracts_bracket_function() {
        let src = r#"---@meta
-- Generated stub.

---@class engine.door : Interactable
---@field public state integer Current door state
---@field private internal_id integer Hidden id
door = {}

--- Opens or breaks the door.
---@param entity integer Target entity
---@return boolean changed Whether state changed
door["break"] = function(entity) end

---@param entity integer
function door.open(entity) end
"#;
        let cfg = Config::default();
        let res = extract_str(src, "stubs/door.lua", "door.lua", "Stubs", &cfg);
        assert_eq!(res.symbols.len(), 1);
        let door = &res.symbols[0];
        assert_eq!(door.id, "door");
        assert_eq!(door.kind, SymbolKind::Class);
        assert_eq!(door.bases, ["Interactable"]);
        let member_ids: Vec<&str> = door.members.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            member_ids,
            ["door.state", "door.break(integer)", "door.open(integer)"]
        );
        assert_eq!(
            door.members[1].comment,
            "Opens or breaks the door.\n\n- entity: Target entity\n\nReturns: changed Whether state changed"
        );
    }

    #[test]
    fn ldoc_tags_and_block_comments_work() {
        let src = r#"--[[
Module header for math helpers.
]]

local M = {}

--- Computes a weighted sum.
-- @tparam number a First operand
-- @tparam number b Second operand
-- @treturn number The weighted sum
function M.mix(a, b)
    return a + b
end

--- Clamps a value.
-- @param v Input value
-- @return Clamped value
function M.clamp(v)
    return v
end

return M
"#;
        let cfg = Config::default();
        let res = extract_str(src, "scripts/util/math.lua", "util/math.lua", "Core", &cfg);
        assert_eq!(res.symbols.len(), 1);
        let m = &res.symbols[0];
        assert_eq!(m.id, "Core.util.math");
        assert_eq!(m.kind, SymbolKind::Module);
        assert_eq!(m.comment, "Module header for math helpers.");
        assert_eq!(m.members[0].id, "Core.util.math.mix(number, number)");
        assert_eq!(m.members[0].return_type.as_deref(), Some("number"));
        assert_eq!(
            m.members[0].comment,
            "Computes a weighted sum.\n\n- a: First operand\n- b: Second operand\n\nReturns: The weighted sum"
        );
        assert_eq!(m.members[1].id, "Core.util.math.clamp(_)");
        assert_eq!(
            m.members[1].comment,
            "Clamps a value.\n\n- v: Input value\n\nReturns: Clamped value"
        );
    }

    #[test]
    fn require_extracts_constant_strings_only() {
        let src = r#"
local A = require("lib.alpha")
local B = require 'lib.beta'
local C = require [[lib.gamma]]
local D = require(prefix .. ".delta")
local E = require(name)
local F = require("a", "b")
"#;
        let cfg = Config::default();
        let res = extract_str(src, "scripts/app.lua", "app.lua", "App", &cfg);
        let targets: Vec<&str> = res.imports.iter().map(|i| i.target.as_str()).collect();
        assert_eq!(targets, ["lib.alpha", "lib.beta", "lib.gamma"]);
    }
}
