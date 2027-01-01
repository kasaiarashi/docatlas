//! Notes-preserving API markdown page writer.
//! Contract: docs/design/pages.md.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::pages::comment_md;
use crate::pages::names::{sha256_hex, FileNames};
use crate::symbols::{Parameter, Symbol, SymbolIndex, SymbolKind};

/// Summary of one `docatlas pages` run.
#[derive(Debug, Default)]
pub struct PagesSummary {
    pub pages: usize,
    pub written: usize,
    pub need_review: usize,
    pub without_symbol: Vec<String>,
    /// The pages that were written, or that a dry run would write.
    pub changed: Vec<String>,
}

/// Ordered key-value store preserving insertion order (for human & orphan sections).
#[derive(Debug, Default, Clone)]
pub struct OrderedSections {
    entries: Vec<(String, String)>,
}

impl OrderedSections {
    pub fn insert(&mut self, key: String, value: String) {
        if let Some((_, v)) = self.entries.iter_mut().find(|(k, _)| k == &key) {
            *v = value;
        } else {
            self.entries.push((key, value));
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

/// Parsed parts of an existing generated page.
#[derive(Debug)]
pub struct ExistingPage {
    pub has_symbol_key: bool,
    pub has_crlf: bool,
    pub raw_content: String,
    pub hash: Option<String>,
    pub needs_review: bool,
    pub human_sections: OrderedSections,
    pub orphaned_sections: OrderedSections,
}

/// Generates or updates all API pages for `index` in `out_dir`.
pub fn write_pages(
    index: &SymbolIndex,
    out_dir: &Path,
    target_audience: Option<&str>,
    audience_levels: &[String],
    dry_run: bool,
) -> Result<PagesSummary, String> {
    if !dry_run {
        fs::create_dir_all(out_dir)
            .map_err(|e| format!("create dir {}: {e}", out_dir.display()))?;
    }

    let file_names = FileNames::from_symbols(&index.symbols);

    // Map (language, enclosing_type) -> nested symbols in index order.
    let mut nested_by_parent: BTreeMap<(&str, &str), Vec<&Symbol>> = BTreeMap::new();
    for sym in &index.symbols {
        if !sym.enclosing_type.is_empty() {
            nested_by_parent
                .entry((sym.language.as_str(), sym.enclosing_type.as_str()))
                .or_default()
                .push(sym);
        }
    }

    let mut summary = PagesSummary::default();
    let mut active_files: BTreeSet<String> = BTreeSet::new();

    for symbol in &index.symbols {
        if let Some(target) = target_audience {
            if symbol.audience != target {
                continue;
            }
        }

        let file_name = file_names.file_name(symbol);
        active_files.insert(file_name.clone());

        let nested_links: Vec<(&str, String)> = nested_by_parent
            .get(&(symbol.language.as_str(), symbol.qualified_name.as_str()))
            .map(|list| {
                list.iter()
                    .filter(|n| {
                        allow_nested_link(
                            &symbol.audience,
                            &n.audience,
                            target_audience,
                            audience_levels,
                        )
                    })
                    .map(|n| (n.name.as_str(), file_names.file_name(n)))
                    .collect()
            })
            .unwrap_or_default();

        let file_path = out_dir.join(&file_name);
        let existing = read_existing_page(&file_path)?;

        // Never overwrite a markdown file that does not have `symbol:` in front matter.
        if let Some(ref ex) = existing {
            if !ex.has_symbol_key {
                continue;
            }
        }

        let (content_lf, needs_review) =
            render_page(symbol, target_audience, &nested_links, existing.as_ref());

        summary.pages += 1;
        if needs_review {
            summary.need_review += 1;
        }

        let output_text = if existing.as_ref().is_some_and(|ex| ex.has_crlf) {
            content_lf.replace('\n', "\r\n")
        } else {
            content_lf
        };

        let unchanged = existing
            .as_ref()
            .is_some_and(|ex| ex.raw_content == output_text);
        if !unchanged {
            if !dry_run {
                fs::write(&file_path, output_text.as_bytes())
                    .map_err(|e| format!("write {}: {e}", file_path.display()))?;
            }
            summary.written += 1;
            summary.changed.push(file_name);
        }
    }

    // Scan for existing generated pages whose symbol is no longer in the index.
    let mut dir_entries: Vec<String> = Vec::new();
    let entries = match fs::read_dir(out_dir) {
        Ok(entries) => Some(entries),
        // A dry run makes no folder.
        Err(e) if dry_run && e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("read dir {}: {e}", out_dir.display())),
    };
    for entry in entries.into_iter().flatten() {
        let entry = entry.map_err(|e| format!("read dir {}: {e}", out_dir.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if !name.ends_with(".md") || active_files.contains(&name) {
            continue;
        }
        dir_entries.push(name);
    }
    dir_entries.sort();

    for name in dir_entries {
        let path = out_dir.join(&name);
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let normalized = normalize_for_parse(&raw);
        let (has_symbol, _, _) = parse_front_matter(&normalized);
        if has_symbol {
            summary.without_symbol.push(name);
        }
    }

    Ok(summary)
}

fn allow_nested_link(
    parent_audience: &str,
    nested_audience: &str,
    target_audience: Option<&str>,
    audience_levels: &[String],
) -> bool {
    if let Some(target) = target_audience {
        return nested_audience == target;
    }
    if nested_audience == parent_audience {
        return true;
    }
    let parent_rank = audience_levels.iter().position(|l| l == parent_audience);
    let nested_rank = audience_levels.iter().position(|l| l == nested_audience);
    match (nested_rank, parent_rank) {
        (Some(nr), Some(pr)) => nr <= pr,
        _ => false,
    }
}

pub fn read_existing_page(path: &Path) -> Result<Option<ExistingPage>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(Some(parse_existing_file(raw)))
}

pub fn normalize_for_parse(raw: &str) -> String {
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    stripped.replace("\r\n", "\n")
}

pub fn parse_existing_file(raw_content: String) -> ExistingPage {
    let has_crlf = raw_content.contains("\r\n");
    let content = normalize_for_parse(&raw_content);

    let (has_symbol_key, hash, needs_review) = parse_front_matter(&content);
    let (main_content, orphaned_content) = split_orphaned_section(&content);

    let human_sections = parse_human_sections(main_content);
    let orphaned_sections = orphaned_content
        .map(parse_human_sections)
        .unwrap_or_default();

    ExistingPage {
        has_symbol_key,
        has_crlf,
        raw_content,
        hash,
        needs_review,
        human_sections,
        orphaned_sections,
    }
}

pub fn parse_front_matter(content_lf: &str) -> (bool, Option<String>, bool) {
    let Some(rest) = content_lf.strip_prefix("---\n") else {
        return (false, None, false);
    };

    let end_idx = if let Some(idx) = rest.find("\n---\n") {
        idx
    } else if let Some(prefix) = rest.strip_suffix("\n---") {
        prefix.len()
    } else {
        return (false, None, false);
    };

    let yaml = &rest[..end_idx];
    let mut has_symbol = false;
    let mut hash = None;
    let mut needs_review = false;

    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("symbol:") {
            has_symbol = true;
        } else if let Some(val) = trimmed.strip_prefix("hash:") {
            hash = Some(val.trim().to_string());
        } else if let Some(val) = trimmed.strip_prefix("needs-review:") {
            needs_review = val.trim().eq_ignore_ascii_case("true");
        }
    }

    (has_symbol, hash, needs_review)
}

/// Splits `content_lf` into `(main_content, Option<orphaned_content>)` at `## Orphaned Symbols`.
pub fn split_orphaned_section(content_lf: &str) -> (&str, Option<&str>) {
    let mut offset = 0usize;
    for line in content_lf.split_inclusive('\n') {
        let without_nl = line.strip_suffix('\n').unwrap_or(line);
        if let Some(after_hashes) = without_nl.strip_prefix("##") {
            if after_hashes.trim_start() == "Orphaned Symbols" {
                let main = &content_lf[..offset];
                let rest = &content_lf[offset + line.len()..];
                return (main, Some(rest));
            }
        }
        offset += line.len();
    }
    (content_lf, None)
}

/// Parses all `<!-- BEGIN HUMAN: id -->...<!-- END HUMAN: id -->` blocks in file order.
pub fn parse_human_sections(text: &str) -> OrderedSections {
    let mut sections = OrderedSections::default();
    let mut pos = 0usize;

    while let Some(open_rel) = text[pos..].find("<!--") {
        let open_start = pos + open_rel;
        let after_open = open_start + 4;
        let Some(tag_end_rel) = text[after_open..].find("-->") else {
            break;
        };
        let tag_end = after_open + tag_end_rel;
        let inner = text[after_open..tag_end].trim();

        let Some(id_raw) = inner.strip_prefix("BEGIN HUMAN:") else {
            pos = tag_end + 3;
            continue;
        };
        let id = id_raw.trim();
        let body_start = tag_end + 3;

        if let Some((body_end, close_end)) = find_matching_end_human(text, body_start, id) {
            sections.insert(id.to_string(), text[body_start..body_end].to_string());
            pos = close_end;
        } else {
            pos = body_start;
        }
    }

    sections
}

fn find_matching_end_human(text: &str, from: usize, target_id: &str) -> Option<(usize, usize)> {
    let mut scan = from;
    while let Some(rel) = text[scan..].find("<!--") {
        let start = scan + rel;
        let after = start + 4;
        let end_rel = text[after..].find("-->")?;
        let tag_end = after + end_rel;
        let inner = text[after..tag_end].trim();
        if let Some(id_raw) = inner.strip_prefix("END HUMAN:") {
            if id_raw.trim() == target_id {
                return Some((start, tag_end + 3));
            }
        }
        scan = tag_end + 3;
    }
    None
}

/// Renders one page with `\n` line endings and returns `(content, needs_review)`.
fn render_page(
    symbol: &Symbol,
    target_audience: Option<&str>,
    nested_links: &[(&str, String)],
    existing: Option<&ExistingPage>,
) -> (String, bool) {
    let members_to_include: Vec<&Symbol> = symbol
        .members
        .iter()
        .filter(|m| target_audience.is_none_or(|t| m.audience == t))
        .collect();

    let lang = symbol.language.as_str();

    // 1. Signature block.
    let signature_code = build_signature_code(symbol, &members_to_include);
    let signature_block = format!(
        "<!-- BEGIN GENERATED: signature -->\n```{lang}\n{signature_code}\n```\n<!-- END GENERATED: signature -->"
    );

    // 2. Comment block.
    let comment = comment_md::format(&symbol.comment);
    let comment_block = if comment.is_empty() {
        String::new()
    } else {
        format!("<!-- BEGIN GENERATED: comment -->\n{comment}\n<!-- END GENERATED: comment -->")
    };

    // 3. Nested types block.
    let nested_block = if nested_links.is_empty() {
        String::new()
    } else {
        let list = nested_links
            .iter()
            .map(|(name, file)| format!("- [`{name}`]({file})"))
            .collect::<Vec<_>>()
            .join("\n");
        format!("<!-- BEGIN GENERATED: nested -->\n{list}\n<!-- END GENERATED: nested -->")
    };

    // 4. Members block (always built for hash).
    let mut members_block = String::from("<!-- BEGIN GENERATED: members -->\n");
    for (i, member) in members_to_include.iter().enumerate() {
        let m_lang = if member.language.is_empty() {
            lang
        } else {
            member.language.as_str()
        };
        members_block.push_str(&format!(
            "### {}\n\n```{m_lang}\n{}\n```",
            member.id, member.signature
        ));
        if member.header != symbol.header {
            let norm_hdr = member.header.replace('\\', "/");
            members_block.push_str(&format!("\n\nHeader: `{norm_hdr}`"));
        }
        let mc = comment_md::format(&member.comment);
        if !mc.is_empty() {
            members_block.push_str("\n\n");
            members_block.push_str(&mc);
        }
        if i + 1 < members_to_include.len() {
            members_block.push_str("\n\n");
        }
    }
    members_block.push_str("\n<!-- END GENERATED: members -->");

    // 5. Hash of generated blocks.
    let generated_text =
        format!("{signature_block}\n{comment_block}\n{nested_block}\n{members_block}");
    let new_hash = sha256_hex(&generated_text);

    // 6. Resolve human sections and orphans.
    let empty_sections = OrderedSections::default();
    let existing_human = existing.map_or(&empty_sections, |e| &e.human_sections);
    let existing_orphans = existing.map_or(&empty_sections, |e| &e.orphaned_sections);

    let mut new_human: BTreeMap<&str, String> = BTreeMap::new();
    let mut consumed: BTreeSet<String> = BTreeSet::new();

    // Top-level symbol human section.
    if let Some(text) = existing_human.get(&symbol.id) {
        new_human.insert(&symbol.id, text.to_string());
        consumed.insert(symbol.id.clone());
    } else if let Some(text) = existing_human.get(&symbol.qualified_name) {
        new_human.insert(&symbol.id, text.to_string());
        consumed.insert(symbol.qualified_name.clone());
    } else {
        new_human.insert(&symbol.id, String::new());
    }

    // Member human sections.
    let current_ids: BTreeSet<&str> = members_to_include.iter().map(|m| m.id.as_str()).collect();
    for member in &members_to_include {
        if let Some(text) = existing_human.get(&member.id) {
            new_human.insert(&member.id, text.to_string());
            consumed.insert(member.id.clone());
        } else {
            let prefix = format!("{}(", member.qualified_name);
            let match_entry = existing_human.iter().find(|(k, _)| {
                !consumed.contains(*k) && !current_ids.contains(*k) && k.starts_with(&prefix)
            });

            if let Some((old_key, old_text)) = match_entry {
                let old_key_owned = old_key.to_string();
                let migrated = migrate_human_section(old_text, &member.parameters);
                consumed.insert(old_key_owned);
                new_human.insert(&member.id, migrated);
            } else {
                new_human.insert(
                    &member.id,
                    build_initial_member_human_section(&member.parameters),
                );
            }
        }
    }

    // Orphans: old orphans stay in order, newly removed documented sections follow.
    let mut final_orphans = existing_orphans.clone();
    for (k, v) in existing_human.iter() {
        if !consumed.contains(k) && is_documented(v) {
            let text = v.trim_matches(['\r', '\n']);
            let combined = match existing_orphans.get(k) {
                Some(older) if is_documented(older) && older.trim_matches(['\r', '\n']) != text => {
                    format!("{}\n\n{text}", older.trim_matches(['\r', '\n']))
                }
                _ => text.to_string(),
            };
            final_orphans.insert(k.to_string(), combined);
        }
    }

    // 7. needs-review rule.
    let existing_needs_review = existing.is_none_or(|e| e.needs_review);
    let existing_hash = existing.and_then(|e| e.hash.as_deref());
    let needs_review = existing_needs_review || existing_hash != Some(new_hash.as_str());

    // 8. Assemble full markdown document.
    let mut doc = String::new();
    let header_norm = symbol.header.replace('\\', "/");

    // Front matter
    doc.push_str("---\n");
    doc.push_str(&format!("symbol: {}\n", symbol.qualified_name));
    doc.push_str(&format!("kind: {}\n", kind_name(symbol)));
    doc.push_str(&format!("module: {}\n", symbol.module));
    doc.push_str(&format!("header: {header_norm}\n"));
    doc.push_str(&format!("audience: {}\n", symbol.audience));
    doc.push_str(&format!("hash: {new_hash}\n"));
    doc.push_str(&format!("needs-review: {needs_review}\n"));
    doc.push_str("---\n\n");

    // Heading
    doc.push_str(&format!("# {}\n\n", symbol.qualified_name));

    // Signature block
    doc.push_str(&signature_block);
    doc.push_str("\n\n");

    // Comment block
    if !comment_block.is_empty() {
        doc.push_str(&comment_block);
        doc.push_str("\n\n");
    }

    // Top-level human section
    let class_human = new_human
        .get(symbol.id.as_str())
        .map(|s| s.trim_matches(['\r', '\n']))
        .unwrap_or("");
    doc.push_str(&format!("<!-- BEGIN HUMAN: {} -->\n", symbol.id));
    if !class_human.is_empty() {
        doc.push_str(class_human);
        doc.push('\n');
    }
    doc.push_str(&format!("<!-- END HUMAN: {} -->\n\n", symbol.id));

    // Nested types
    if !nested_block.is_empty() {
        doc.push_str("## Nested Types\n\n");
        doc.push_str(&nested_block);
        doc.push_str("\n\n");
    }

    // Members + Member Documentation
    if !members_to_include.is_empty() {
        doc.push_str("## Members\n\n");
        doc.push_str(&members_block);
        doc.push_str("\n\n");

        doc.push_str("## Member Documentation\n\n");
        for (i, member) in members_to_include.iter().enumerate() {
            let m_human = new_human
                .get(member.id.as_str())
                .map(|s| s.trim_matches(['\r', '\n']))
                .unwrap_or("");
            doc.push_str(&format!("### {}\n\n", member.id));
            doc.push_str(&format!("<!-- BEGIN HUMAN: {} -->\n", member.id));
            if !m_human.is_empty() {
                doc.push_str(m_human);
                doc.push('\n');
            }
            doc.push_str(&format!("<!-- END HUMAN: {} -->", member.id));
            if i + 1 < members_to_include.len() {
                doc.push_str("\n\n");
            }
        }
        doc.push('\n');
    }

    // Orphaned Symbols
    if !final_orphans.is_empty() {
        doc.push_str("\n## Orphaned Symbols\n\n");
        let total = final_orphans.len();
        for (i, (key, val)) in final_orphans.iter().enumerate() {
            let orphan_text = val.trim_matches(['\r', '\n']);
            doc.push_str(&format!("### {key}\n\n"));
            doc.push_str(&format!("<!-- BEGIN HUMAN: {key} -->\n"));
            if !orphan_text.is_empty() {
                doc.push_str(orphan_text);
                doc.push('\n');
            }
            doc.push_str(&format!("<!-- END HUMAN: {key} -->"));
            if i + 1 < total {
                doc.push_str("\n\n");
            }
        }
        doc.push('\n');
    }

    (doc, needs_review)
}

/// Front-matter and coverage kind label for a symbol.
pub fn kind_name(symbol: &Symbol) -> &str {
    if let Some(ref label) = symbol.kind_label {
        if !label.is_empty() {
            return label.as_str();
        }
    }
    match symbol.kind {
        SymbolKind::Class => "class",
        SymbolKind::Struct => "struct",
        SymbolKind::Union => "union",
        SymbolKind::Enum => "enum",
        SymbolKind::Interface => "interface",
        SymbolKind::Trait => "trait",
        SymbolKind::Module => "module",
        SymbolKind::FunctionGroup | SymbolKind::Function => "function",
        SymbolKind::Method => "method",
        SymbolKind::Field => "field",
        SymbolKind::Property => "property",
        SymbolKind::Event => "event",
        SymbolKind::Enumerator => "enumerator",
        SymbolKind::Alias => "alias",
        SymbolKind::Constant => "constant",
        SymbolKind::Variable => "variable",
        SymbolKind::Concept => "concept",
        SymbolKind::Macro => "macro",
        SymbolKind::Other => "other",
    }
}

pub fn build_signature_code(symbol: &Symbol, members_to_include: &[&Symbol]) -> String {
    if symbol.kind == SymbolKind::FunctionGroup && !members_to_include.is_empty() {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut sigs: Vec<&str> = Vec::new();
        for m in members_to_include {
            if seen.insert(m.signature.as_str()) {
                sigs.push(m.signature.as_str());
            }
        }
        return sigs.join("\n");
    }
    symbol.signature.clone()
}

pub fn build_initial_member_human_section(parameters: &[Parameter]) -> String {
    let named: Vec<&Parameter> = parameters.iter().filter(|p| !p.name.is_empty()).collect();
    if named.is_empty() {
        return String::new();
    }
    let mut out = String::from("| Parameter | Description |\n| --- | --- |");
    for p in named {
        out.push_str(&format!("\n| `{}` | |", p.name));
    }
    out
}

pub fn migrate_human_section(old_text: &str, parameters: &[Parameter]) -> String {
    let named: Vec<&Parameter> = parameters.iter().filter(|p| !p.name.is_empty()).collect();

    // Extract existing `| `name` | description |` rows.
    let mut descriptions: BTreeMap<String, String> = BTreeMap::new();
    for line in old_text.lines() {
        if let Some((name, desc)) = parse_parameter_row(line) {
            descriptions.insert(name, desc);
        }
    }

    // Keep all non-table lines.
    let free_lines: Vec<&str> = old_text
        .split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim_start().starts_with('|'))
        .collect();
    let free_text = free_lines.join("\n");
    let free_text = free_text.trim_matches(['\r', '\n']);

    if named.is_empty() {
        return free_text.to_string();
    }

    let mut table = String::from("| Parameter | Description |\n| --- | --- |");
    for p in named {
        let desc = descriptions.get(&p.name).map(String::as_str).unwrap_or("");
        if desc.is_empty() {
            table.push_str(&format!("\n| `{}` | |", p.name));
        } else {
            table.push_str(&format!("\n| `{}` | {desc} |", p.name));
        }
    }

    if free_text.is_empty() {
        table
    } else {
        format!("{free_text}\n\n{table}")
    }
}

/// Parses `^\|\s*`([^`]+)`\s*\|\s*([^|\r\n]*)\|`.
fn parse_parameter_row(line: &str) -> Option<(String, String)> {
    let line = line.trim_end_matches('\r');
    let rest = line.strip_prefix('|')?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('`')?;
    let tick_end = rest.find('`')?;
    if tick_end == 0 {
        return None;
    }
    let param_name = rest[..tick_end].trim().to_string();
    let rest = rest[tick_end + 1..].trim_start();
    let rest = rest.strip_prefix('|')?;
    let pipe_end = rest.find('|')?;
    let desc = rest[..pipe_end].trim().to_string();
    Some((param_name, desc))
}

/// What `--prune` did with a page whose symbol is gone.
#[derive(Debug, PartialEq, Eq)]
pub enum Pruned {
    /// No human text: the file is removed.
    Deleted,
    /// Human text: the page stays and gets `orphan: true`.
    Kept,
    /// Not a page that the writer made: it is not touched.
    Skipped,
}

/// Removes a stale page, or marks it when a person has written in it.
pub fn prune_page(path: &Path) -> Result<Pruned, String> {
    let Some(page) = read_existing_page(path)? else {
        return Ok(Pruned::Skipped);
    };
    if page.hash.is_none() {
        return Ok(Pruned::Skipped);
    }
    if !has_human_text(&page) {
        fs::remove_file(path).map_err(|e| format!("remove {}: {e}", path.display()))?;
        return Ok(Pruned::Deleted);
    }
    let end = if page.has_crlf { "\r\n" } else { "\n" };
    let marked = format!("orphan: true{end}");
    let raw = &page.raw_content;
    // The line that closes the front matter.
    if let Some(close) = raw.find(&format!("{end}---{end}")) {
        let at = close + end.len();
        if !raw[..at].contains(&marked) {
            let text = format!("{}{marked}{}", &raw[..at], &raw[at..]);
            fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))?;
        }
    }
    Ok(Pruned::Kept)
}

/// True for a filled note, and for any text that stands outside the blocks of the writer.
fn has_human_text(page: &ExistingPage) -> bool {
    let sections = [&page.human_sections, &page.orphaned_sections];
    if sections
        .iter()
        .any(|s| s.iter().any(|(_, text)| is_documented(text)))
    {
        return true;
    }
    let ids: BTreeSet<&str> = sections
        .iter()
        .flat_map(|s| s.iter().map(|(id, _)| id))
        .collect();
    let content = normalize_for_parse(&page.raw_content);
    let body = content
        .split_once("\n---\n")
        .map_or(content.as_str(), |(_, body)| body);
    let mut block: Option<&str> = None;
    let mut title = false;
    for line in body.lines().map(str::trim_end) {
        if let Some(end) = block {
            if line.starts_with(end) {
                block = None;
            }
        } else if line.starts_with("<!-- BEGIN GENERATED:") {
            block = Some("<!-- END GENERATED:");
        } else if line.starts_with("<!-- BEGIN HUMAN:") {
            block = Some("<!-- END HUMAN:");
        } else if !title && line.starts_with("# ") {
            title = true;
        } else if !line.is_empty()
            && !matches!(
                line,
                "## Nested Types"
                    | "## Members"
                    | "## Member Documentation"
                    | "## Orphaned Symbols"
            )
            && !line.strip_prefix("### ").is_some_and(|id| ids.contains(id))
        {
            return true;
        }
    }
    false
}

/// True when a human section contains any non-table prose or at least one filled parameter description.
pub fn is_documented(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    for raw_line in text.split('\n') {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('|') && line.ends_with('|') {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 3 {
                let col1 = parts[1].trim();
                let col2 = parts[2].trim();
                if col1 != "Parameter" && col1 != "---" && !col2.is_empty() {
                    return true;
                }
            }
        } else {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(name: &str, ty: &str) -> Parameter {
        Parameter {
            name: name.into(),
            ty: ty.into(),
            default: None,
        }
    }

    #[test]
    fn is_documented_distinguishes_stubs_from_notes() {
        assert!(!is_documented(""));
        assert!(!is_documented("   \n\t\n"));
        assert!(!is_documented(
            "| Parameter | Description |\n| --- | --- |\n| `a` | |\n| `b` |   |"
        ));
        assert!(is_documented(
            "| Parameter | Description |\n| --- | --- |\n| `a` | The first value. |\n| `b` | |"
        ));
        assert!(is_documented(
            "Some prose.\n\n| Parameter | Description |\n| --- | --- |\n| `a` | |"
        ));
    }

    #[test]
    fn migrate_keeps_free_text_and_matching_param_descriptions() {
        let old = "Sends data.\n\n| Parameter | Description |\n| --- | --- |\n| `packet` | The payload. |\n| `oldParam` | Gone. |\n";
        let migrated = migrate_human_section(
            old,
            &[
                param("packet", "const Packet&"),
                param("", "int"),
                param("priority", "int"),
            ],
        );
        assert_eq!(
            migrated,
            "Sends data.\n\n| Parameter | Description |\n| --- | --- |\n| `packet` | The payload. |\n| `priority` | |"
        );
    }

    #[test]
    fn migrate_to_zero_params_keeps_only_free_text() {
        let old = "Does work.\n\n| Parameter | Description |\n| --- | --- |\n| `x` | Old. |";
        assert_eq!(migrate_human_section(old, &[]), "Does work.");
    }

    #[test]
    fn parse_human_sections_preserves_order_and_splits_orphans() {
        let doc = "---\nsymbol: Foo\nhash: abc\nneeds-review: false\n---\n\n\
<!-- BEGIN HUMAN: Foo -->\nTop\n<!-- END HUMAN: Foo -->\n\n\
<!-- BEGIN HUMAN: Foo::B() -->\nSecond\n<!-- END HUMAN: Foo::B() -->\n\n\
<!-- BEGIN HUMAN: Foo::A() -->\nFirst\n<!-- END HUMAN: Foo::A() -->\n\n\
## Orphaned Symbols\n\n\
<!-- BEGIN HUMAN: Foo::Old() -->\nGone\n<!-- END HUMAN: Foo::Old() -->\n";
        let parsed = parse_existing_file(doc.to_string());
        assert!(parsed.has_symbol_key);
        assert_eq!(parsed.hash.as_deref(), Some("abc"));
        assert!(!parsed.needs_review);
        let keys: Vec<&str> = parsed.human_sections.iter().map(|(k, _)| k).collect();
        assert_eq!(keys, vec!["Foo", "Foo::B()", "Foo::A()"]);
        let okeys: Vec<&str> = parsed.orphaned_sections.iter().map(|(k, _)| k).collect();
        assert_eq!(okeys, vec!["Foo::Old()"]);
    }
}
