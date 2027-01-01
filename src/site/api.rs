//! API symbol page layout and cross-links.

use crate::config::Config;
use crate::graph::{Fence, Graph, Node, Section};
use crate::site::build::BuildPlan;
use crate::site::highlight::highlight_html;
use crate::site::lang::{
    csharp_namespace, parent_qualified, qualified_separator, scopes, short_name,
};
use crate::site::markdown::{readable, render_body, MdContext};
use crate::site::nav::NavItem;
use crate::site::page_parts::{orphan_lines, page_parts, Part};
use crate::site::paths::{page_href, root_prefix};
use crate::site::redact::{clear, MARK};
use crate::site::template::escape_html;
use crate::symbols::Symbol;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

const FENCE: &str = "```";

pub struct ApiRegistry {
    /// The folder of the API pages, without a final `/`. Empty when they are at the root.
    pub folder: String,
    /// Qualified symbol name to node ids: more than one when languages share the name.
    by_qualified: BTreeMap<String, Vec<String>>,
    /// Short name to node ids (for uniqueness checks).
    by_short: BTreeMap<String, Vec<String>>,
    /// Module name to top-level symbol node ids (sorted by title).
    pub by_module: BTreeMap<String, Vec<String>>,
    /// Node id of the outer type to the node ids of its nested types.
    nested_under: BTreeMap<String, Vec<String>>,
    /// Node id to language.
    langs: BTreeMap<String, String>,
    /// True when the API pages use more than one `language` from the index.
    pub show_language_badges: bool,
}

impl ApiRegistry {
    /// `langs` has the languages that the symbol index knows, by node id.
    pub fn build(graph: &Graph, mut langs: BTreeMap<String, String>) -> Self {
        let mut by_qualified: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_short: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_module: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        let mut nested_under: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

        let pages = || {
            graph
                .nodes
                .values()
                .filter_map(|n| n.meta.get("symbol").map(|s| (n, s)))
        };
        // All pages are in one flat folder (docs/design/pages.md).
        let folder = pages()
            .next()
            .and_then(|(n, _)| n.id.rsplit_once('/'))
            .map(|(folder, _)| folder.to_string())
            .unwrap_or_default();
        for (node, symbol) in pages() {
            let lang = langs
                .entry(node.id.clone())
                .or_insert_with(|| page_language_of(symbol, node));
            by_short
                .entry(short_name(symbol, lang))
                .or_default()
                .push(node.id.clone());
            by_qualified
                .entry(symbol.clone())
                .or_default()
                .push(node.id.clone());
        }
        for (node, symbol) in pages() {
            let lang = &langs[&node.id];
            let entry = (node.title.clone(), node.id.clone());
            let outer = parent_qualified(symbol, lang)
                .and_then(|p| by_qualified.get(&p))
                .and_then(|ids| ids.iter().find(|id| langs[*id] == *lang));
            match outer {
                Some(outer) => nested_under.entry(outer.clone()).or_default().push(entry),
                None => by_module
                    .entry(module_of(node).to_string())
                    .or_default()
                    .push(entry),
            }
        }

        for v in by_module.values_mut() {
            v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        }
        for v in nested_under.values_mut() {
            v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        }

        let by_module = by_module
            .into_iter()
            .map(|(m, v)| (m, v.into_iter().map(|(_, id)| id).collect()))
            .collect();

        let nested_under = nested_under
            .into_iter()
            .map(|(m, v)| (m, v.into_iter().map(|(_, id)| id).collect()))
            .collect();

        let show_language_badges = langs.values().collect::<BTreeSet<_>>().len() > 1;

        ApiRegistry {
            folder,
            by_qualified,
            by_short,
            by_module,
            nested_under,
            langs,
            show_language_badges,
        }
    }

    fn language_of(&self, page_id: &str) -> &str {
        self.langs.get(page_id).map_or("cpp", String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.by_qualified.is_empty()
    }

    pub fn page_ids(&self) -> impl Iterator<Item = &String> {
        self.by_qualified.values().flatten()
    }

    /// Id of the list of all modules.
    pub fn overview_id(&self) -> String {
        self.id("index")
    }

    /// Id of the list of one module.
    pub fn module_id(&self, module: &str) -> String {
        self.id(&format!("_module/{module}"))
    }

    fn id(&self, name: &str) -> String {
        if self.folder.is_empty() {
            name.to_string()
        } else {
            format!("{}/{name}", self.folder)
        }
    }

    /// The page of a type name in the scope of `page_symbol`: the scope itself, each scope around
    /// it, the global scope, then a name that only one page has.
    fn resolve(&self, name: &str, page_symbol: &str, page_lang: &str) -> Option<&str> {
        let sep = qualified_separator(page_lang);
        std::iter::once(page_symbol.to_string())
            .chain(scopes(page_symbol, page_lang))
            .map(|scope| format!("{scope}{sep}{name}"))
            .chain([name.to_string()])
            .find_map(|qn| {
                let ids = self.by_qualified.get(&qn)?;
                // Another language can have a type with the same name.
                ids.iter()
                    .find(|id| self.language_of(id) == page_lang)
                    .or(ids.first())
            })
            .or_else(|| match self.by_short.get(name).map(Vec::as_slice) {
                Some([only]) => Some(only),
                _ => None,
            })
            .filter(|id| {
                self.by_qualified
                    .get(page_symbol)
                    .is_none_or(|own| !own.contains(id))
            })
            .map(String::as_str)
    }
}

fn module_of(node: &Node) -> &str {
    node.meta
        .get("module")
        .map(String::as_str)
        .filter(|m| !m.is_empty())
        .unwrap_or("General")
}

/// The language of a page that is not in the symbol index.
fn page_language_of(symbol: &str, node: &Node) -> String {
    let body = node.lines.join("\n");
    let sig = block(&body, "signature").map_or("", |at| &body[at]);
    if let Some(lang) = crate::site::lang::signature_fence_lang(sig) {
        return lang;
    }
    crate::site::lang::infer_language_from_qualified(symbol).to_string()
}

pub fn api_display_heading(plan: &BuildPlan, node: &Node) -> String {
    if let Some(sym) = plan.symbol(node) {
        return crate::site::lang::display_qualified_name(sym);
    }
    node.title.clone()
}

pub struct ParsedPage {
    pub signature: String,
    pub comment: String,
    pub symbol_human: String,
    pub nested: String,
    pub members_raw: String,
    pub member_human: BTreeMap<String, String>,
    /// Where the parts stand in the page body, for the sections of their headings.
    comment_at: Range<usize>,
    nested_at: Range<usize>,
    members_at: usize,
    human_at: BTreeMap<String, Range<usize>>,
}

pub fn parse_page_body(body: &str, symbol: &str) -> ParsedPage {
    let human_at = collect_human_sections(body);
    let human: BTreeMap<String, String> = human_at
        .iter()
        .map(|(id, at)| (id.clone(), body[at.clone()].trim().to_string()))
        .collect();
    let part = |name| {
        let at = block(body, name).unwrap_or_default();
        (body[at.clone()].to_string(), at)
    };
    let (comment, comment_at) = part("comment");
    let (nested, nested_at) = part("nested");
    let (members_raw, members_at) = part("members");
    ParsedPage {
        signature: part("signature").0,
        comment,
        symbol_human: human.get(symbol).cloned().unwrap_or_default(),
        nested,
        members_raw,
        member_human: human,
        comment_at,
        nested_at,
        members_at: members_at.start,
        human_at,
    }
}

/// Where the text of a generated block stands, without the space around it.
fn block(text: &str, name: &str) -> Option<Range<usize>> {
    let begin = format!("<!-- BEGIN GENERATED: {name} -->");
    let end = format!("<!-- END GENERATED: {name} -->");
    let start = text.find(&begin)? + begin.len();
    let rest = &text[start..];
    let inner = &rest[..rest.find(&end)?];
    let from = start + inner.len() - inner.trim_start().len();
    Some(from..from + inner.trim().len())
}

fn collect_human_sections(body: &str) -> BTreeMap<String, Range<usize>> {
    const BEGIN: &str = "<!-- BEGIN HUMAN: ";
    let mut out = BTreeMap::new();
    let mut rest = body;
    while let Some(start) = rest.find(BEGIN) {
        rest = &rest[start + BEGIN.len()..];
        let Some((id, tail)) = rest.split_once(" -->") else {
            break;
        };
        if let Some((text, _)) = tail.split_once(&format!("<!-- END HUMAN: {id} -->")) {
            // The first section wins: an orphan below can have the same id.
            let from = body.len() - tail.len();
            out.entry(id.to_string()).or_insert(from..from + text.len());
        }
        rest = tail;
    }
    out
}

/// Where each line of the page starts in its body.
fn line_starts(node: &Node) -> Vec<usize> {
    let mut next = 0;
    node.lines
        .iter()
        .map(|line| {
            let start = next;
            next += line.len() + 1;
            start
        })
        .collect()
}

/// The sections of the page whose heading line starts in `at`, with the slugs of the page. The
/// ranges of `at` stand in file order, as the sections do.
fn sections_in(node: &Node, starts: &[usize], at: &[Range<usize>]) -> Vec<Section> {
    at.iter()
        .flat_map(|a| {
            let from = node.sections.partition_point(|s| starts[s.start] < a.start);
            node.sections[from..]
                .iter()
                .take_while(|s| starts[s.start] < a.end)
                .cloned()
        })
        .collect()
}

/// The ids of the members that the page lists.
pub fn member_ids(body: &str) -> BTreeSet<String> {
    let raw = block(body, "members").map_or("", |at| &body[at]);
    parse_members(raw).into_iter().map(|m| m.id).collect()
}

#[derive(Clone, Debug)]
struct GenMember {
    id: String,
    /// The word of the code fence.
    lang: String,
    signature: String,
    comment: String,
    /// The lines below the heading of the member, in the block of the members.
    at: Range<usize>,
}

fn parse_members(raw: &str) -> Vec<GenMember> {
    let mut members: Vec<GenMember> = Vec::new();
    let mut fence = Fence::default();
    let mut in_signature = false;
    let mut next = 0;
    for full in raw.split_inclusive('\n') {
        let start = next;
        next += full.len();
        let line = full.trim_end_matches(['\n', '\r']);
        let was_code = in_signature;
        let is_code = fence.is_code(line);
        if !is_code {
            if let Some(id) = line.strip_prefix("### ") {
                if let Some(last) = members.last_mut() {
                    last.at.end = start;
                }
                members.push(GenMember {
                    id: id.trim().to_string(),
                    lang: String::new(),
                    signature: String::new(),
                    comment: String::new(),
                    at: next..raw.len(),
                });
                continue;
            }
        }
        let Some(m) = members.last_mut() else {
            continue;
        };
        // The first code block is the signature. A later one belongs to the comment.
        if is_code && !was_code && m.lang.is_empty() && is_blank(&m.comment) {
            m.lang = line
                .trim()
                .trim_start_matches(['`', '~'])
                .trim()
                .to_string();
            if m.lang.is_empty() {
                m.lang = "text".into();
            }
            in_signature = true;
        } else if in_signature {
            in_signature = fence.is_open();
            if in_signature {
                m.signature.push_str(line);
                m.signature.push('\n');
            }
        } else {
            m.comment.push_str(line);
            m.comment.push('\n');
        }
    }
    for m in &mut members {
        m.signature = m.signature.trim().to_string();
        m.comment = m.comment.trim().to_string();
    }
    members
}

pub struct ApiRenderOutput {
    pub html: String,
    pub badges: String,
    pub meta: String,
    pub kind: String,
    pub warnings: Vec<String>,
    /// The files that the page links, as paths below the graph root.
    pub files: BTreeSet<String>,
}

pub fn count_pages_with_orphans(plan: &BuildPlan) -> usize {
    plan.visible
        .iter()
        .filter(|id| plan.graph.nodes[*id].is_api())
        .filter(|id| page_has_orphans(&plan.graph.nodes[*id]))
        .count()
}

fn page_has_orphans(node: &Node) -> bool {
    let text = node.lines.join("\n");
    let Some(start) = text.find("## Orphaned Symbols") else {
        return false;
    };
    let rest = &text[start + "## Orphaned Symbols".len()..];
    rest.lines()
        .any(|l| l.trim_start().starts_with('-') || l.trim_start().starts_with('*'))
}

pub fn render_api_page(plan: &BuildPlan, registry: &ApiRegistry, page_id: &str) -> ApiRenderOutput {
    let node = &plan.graph.nodes[page_id];
    let body = node.lines.join("\n");
    let symbol = node.meta.get("symbol").cloned().unwrap_or_default();
    let parsed = parse_page_body(&body, &symbol);
    let page_lang = registry.language_of(page_id).to_string();

    let gated = &plan.gated;
    let starts = line_starts(node);
    // The first member with a name has the address.
    let mut member_slugs: HashMap<&str, &str> = HashMap::new();
    for s in node.sections.iter().filter(|s| s.level == 3) {
        member_slugs.entry(&s.heading).or_insert(&s.slug);
    }
    // The title of the page is in no part, so each heading of a part stays.
    let part = |text: &str, at: &[Range<usize>]| {
        let sections = sections_in(node, &starts, at);
        let ctx = MdContext {
            graph: &plan.graph,
            node_id: page_id,
            shell_id: page_id,
            sections: &sections,
            skip_first_h1: false,
            gated,
        };
        render_body(&ctx, text)
    };
    let top_sym = plan.symbol(node);

    let mut warnings = Vec::new();
    let mut files = BTreeSet::new();
    let kind = top_sym
        .and_then(|s| s.kind_label.as_deref())
        .or_else(|| node.meta.get("kind_label").map(String::as_str))
        .or_else(|| node.meta.get("kind").map(String::as_str))
        .unwrap_or("symbol")
        .to_string();

    let badges = badges_html(&plan.config, node, plan.show_audience_badges);
    let meta = meta_html(plan, node, top_sym, registry, page_id, &page_lang);

    let mut html = String::new();
    html.push_str(&render_signature_block(
        &parsed.signature,
        page_id,
        registry,
        &symbol,
        &page_lang,
    ));

    if !is_blank(&parsed.comment) {
        let c = part(&parsed.comment, std::slice::from_ref(&parsed.comment_at));
        warnings.extend(c.warnings);
        files.extend(c.files);
        // A heading of the author with the same address keeps it.
        let id = if node.sections.iter().any(|s| s.slug == "description") {
            ""
        } else {
            " id=\"description\""
        };
        html.push_str(&format!(
            "<section class=\"da-api-section\"{id}><h2>Description</h2>{}</section>\n",
            c.html
        ));
    }

    if !parsed.symbol_human.is_empty() && !is_empty_stub(&parsed.symbol_human) {
        let at: Vec<_> = parsed.human_at.get(&symbol).cloned().into_iter().collect();
        let h = part(&parsed.symbol_human, &at);
        warnings.extend(h.warnings);
        files.extend(h.files);
        html.push_str(&format!(
            "<section class=\"da-api-notes\">{}</section>\n",
            h.html
        ));
    }

    if !is_blank(&parsed.nested) {
        let n = part(&parsed.nested, std::slice::from_ref(&parsed.nested_at));
        warnings.extend(n.warnings);
        files.extend(n.files);
        html.push_str(&format!(
            "<section class=\"da-api-section\"><h2>Nested types</h2>{}</section>\n",
            n.html
        ));
    }

    let members = parse_members(&parsed.members_raw);
    if !members.is_empty() {
        // The address of the heading in the page file: a note above can have "members" already.
        let above = sections_in(node, &starts, std::slice::from_ref(&(0..parsed.members_at)));
        let id = above
            .iter()
            .rfind(|s| s.level == 2 && s.heading == "Members")
            .map_or("members", |s| s.slug.as_str());
        html.push_str(&format!(
            "<section class=\"da-api-section\" id=\"{}\"><h2>Members</h2>\n",
            escape_html(id)
        ));
        html.push_str("<table class=\"da-members-table\"><thead><tr><th>Name</th><th>Description</th></tr></thead><tbody>");
        for m in &members {
            let slug = member_slugs.get(m.id.as_str()).copied();
            let short = short_member_name(&symbol, &m.id, &page_lang);
            let desc = first_sentence(&readable(&clear(&m.comment)).replace(MARK, ""));
            let anchor = slug
                .as_ref()
                .map(|s| format!("#{}", escape_html(s)))
                .unwrap_or_default();
            let name_cell = if anchor.is_empty() {
                escape_html(&short)
            } else {
                format!("<a href=\"{anchor}\">{}</a>", escape_html(&short))
            };
            html.push_str(&format!(
                "<tr><td>{name_cell}</td><td>{}</td></tr>",
                escape_html(&desc)
            ));
        }
        html.push_str("</tbody></table>\n");

        for m in &members {
            let slug = member_slugs.get(m.id.as_str()).copied();
            let human = parsed.member_human.get(&m.id).cloned().unwrap_or_default();
            let idx_member = top_sym.and_then(|s| s.members.iter().find(|x| x.id == m.id));
            let comment_at = parsed.members_at + m.at.start..parsed.members_at + m.at.end;
            let comment = part(&m.comment, std::slice::from_ref(&comment_at));
            let at: Vec<_> = parsed.human_at.get(&m.id).cloned().into_iter().collect();
            let notes = part(&human, &at);
            warnings.extend(comment.warnings);
            files.extend(comment.files);
            warnings.extend(notes.warnings);
            files.extend(notes.files);
            html.push_str(&render_member_detail(
                plan,
                registry,
                page_id,
                &symbol,
                &page_lang,
                m,
                &comment.html,
                if is_empty_stub(&human) {
                    ""
                } else {
                    &notes.html
                },
                slug,
                idx_member,
            ));
        }
        html.push_str("</section>\n");
    }

    let unknown = unknown_pieces(&body, &parsed, &symbol);
    if !unknown.is_empty() {
        warnings.push(format!(
            "unknown content in API page {page_id} (shown at end)"
        ));
        // Each piece by itself: a fence without an end cannot take the next piece with it.
        let mut shown = String::new();
        for at in &unknown {
            let u = part(&body[at.clone()], std::slice::from_ref(at));
            warnings.extend(u.warnings);
            files.extend(u.files);
            shown.push_str(&u.html);
        }
        html.push_str(&format!(
            "<section class=\"da-api-unknown\"><p class=\"da-warn\">Content not part of the API layout</p>{}</section>\n",
            shown
        ));
    }

    ApiRenderOutput {
        html,
        badges,
        meta,
        kind: escape_html(&kind),
        warnings,
        files,
    }
}

/// True when a reader sees nothing of `text`: it has at most the places of removed comments.
fn is_blank(text: &str) -> bool {
    clear(text).trim().is_empty()
}

fn is_empty_stub(text: &str) -> bool {
    let text = clear(text);
    let t = text.trim();
    t.is_empty()
        || (t.starts_with("| Parameter |")
            && t.lines().all(|l| {
                l.trim().is_empty()
                    || l.starts_with("| Parameter")
                    || l.starts_with("| ---")
                    || l.trim()
                        .strip_prefix('|')
                        .map(|r| {
                            let c: Vec<_> = r.split('|').collect();
                            c.len() >= 2 && c[1].trim().is_empty()
                        })
                        .unwrap_or(false)
            }))
}

fn first_sentence(text: &str) -> String {
    let t = text.trim();
    if t.is_empty() {
        return String::new();
    }
    t.split('.')
        .next()
        .map(|s| {
            let s = s.trim();
            if t.contains('.') {
                format!("{s}.")
            } else {
                s.to_string()
            }
        })
        .unwrap_or_else(|| t.to_string())
}

fn short_member_name(page_symbol: &str, member_id: &str, language: &str) -> String {
    let sep = qualified_separator(language);
    member_id
        .strip_prefix(&format!("{page_symbol}{sep}"))
        .unwrap_or(member_id)
        .to_string()
}

fn render_signature_block(
    raw: &str,
    page_id: &str,
    registry: &ApiRegistry,
    page_symbol: &str,
    page_lang: &str,
) -> String {
    let mut out = String::from("<div class=\"da-signature\">");
    for (idx, part) in raw.split(FENCE).enumerate() {
        if idx % 2 == 1 {
            let trimmed = part.trim_start();
            let (lang, code) = if let Some(nl) = trimmed.find('\n') {
                (&trimmed[..nl], trimmed[nl + 1..].trim_end())
            } else {
                (page_lang, trimmed)
            };
            if code.is_empty() {
                continue;
            }
            let highlighted = highlight_html(lang, code);
            let linked =
                link_highlighted_types(&highlighted, page_symbol, page_lang, registry, page_id);
            out.push_str(&format!(
                "<pre class=\"da-code da-signature-code\" data-lang=\"{}\"><code>{}</code></pre>",
                escape_html(lang),
                linked
            ));
        }
    }
    out.push_str("</div>");
    out
}

fn link_highlighted_types(
    highlighted: &str,
    page_symbol: &str,
    page_lang: &str,
    registry: &ApiRegistry,
    page_id: &str,
) -> String {
    const OPEN: &str = r#"<span class="hl-ty">"#;
    const CLOSE: &str = "</span>";
    let mut out = String::with_capacity(highlighted.len());
    let mut rest = highlighted;
    while let Some(start) = rest.find(OPEN) {
        let (before, after) = rest.split_at(start + OPEN.len());
        let Some(end) = after.find(CLOSE) else {
            break;
        };
        let name = &after[..end];
        match registry
            .resolve(name, page_symbol, page_lang)
            .filter(|_| name.len() >= 2)
        {
            Some(id) => {
                out.push_str(&before[..start]);
                out.push_str(&format!(
                    r#"<a href="{}" class="da-type-link hl-ty">{name}</a>"#,
                    escape_html(&page_href(page_id, id, None)),
                ));
            }
            None => {
                out.push_str(before);
                out.push_str(&after[..end + CLOSE.len()]);
            }
        }
        rest = &after[end + CLOSE.len()..];
    }
    out.push_str(rest);
    out
}

#[allow(clippy::too_many_arguments)]
fn render_member_detail(
    plan: &BuildPlan,
    registry: &ApiRegistry,
    page_id: &str,
    page_symbol: &str,
    page_lang: &str,
    m: &GenMember,
    comment_html: &str,
    human_html: &str,
    slug: Option<&str>,
    idx_member: Option<&Symbol>,
) -> String {
    let short = short_member_name(page_symbol, &m.id, page_lang);
    let anchor = slug
        .map(|s| {
            format!(
                "<a id=\"{}\" class=\"da-anchor\" href=\"#{}\"></a>",
                escape_html(s),
                escape_html(s)
            )
        })
        .unwrap_or_default();
    let sig = if m.signature.is_empty() {
        String::new()
    } else {
        let lang = if m.lang.is_empty() {
            page_lang
        } else {
            &m.lang
        };
        let h = highlight_html(lang, &m.signature);
        let linked = link_highlighted_types(&h, page_symbol, page_lang, registry, page_id);
        format!(
            "<pre class=\"da-code\" data-lang=\"{}\"><code>{linked}</code></pre>",
            escape_html(&m.lang)
        )
    };
    let comment = if is_blank(&m.comment) {
        ""
    } else {
        comment_html
    };
    let return_row = idx_member
        .and_then(|s| s.return_type.as_ref())
        .filter(|t| !t.is_empty())
        .map(|t| {
            format!(
                "<p class=\"da-api-return\"><strong>Returns</strong> <code>{}</code></p>",
                escape_html(t)
            )
        })
        .unwrap_or_default();
    let member_badge = if plan.show_audience_badges {
        idx_member
            .filter(|m| {
                let first = plan
                    .config
                    .audience
                    .levels
                    .first()
                    .map(String::as_str)
                    .unwrap_or("public");
                m.audience != first
            })
            .map(|m| {
                format!(
                    " <span class=\"da-badge da-badge-restricted\">{}</span>",
                    escape_html(&m.audience)
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    format!(
        "<article class=\"da-member\"><h3>{anchor}{}{member_badge}</h3>{sig}{comment}{return_row}<div class=\"da-member-docs\">{human_html}</div></article>\n",
        escape_html(&short)
    )
}

fn badges_html(config: &Config, node: &Node, show_audience: bool) -> String {
    let mut html = String::from("<div class=\"da-badge-row\">");
    if show_audience {
        let aud = node
            .meta
            .get("audience")
            .map(|s| s.as_str())
            .unwrap_or("public");
        let first = config
            .audience
            .levels
            .first()
            .map(|s| s.as_str())
            .unwrap_or("public");
        let badge_class = if aud == first {
            "da-badge da-badge-public"
        } else {
            "da-badge da-badge-restricted"
        };
        html.push_str(&format!(
            "<span class=\"{badge_class}\">{}</span>",
            escape_html(aud)
        ));
    }
    if config.site.show_review && node.meta.get("needs-review").map(|s| s.as_str()) == Some("true")
    {
        html.push_str("<span class=\"da-badge da-badge-review\">Needs review</span>");
    }
    html.push_str("</div>");
    html
}

/// The text of the page that the layout does not know, as the pieces of the body in file order.
/// The layout has only what the page writer writes: the title, its own headings, the headings of
/// the members and the blocks. The orphaned symbols are not shown. A human block that the layout
/// does not show is unknown text too: its id is no member of the page, or a block above has the id.
fn unknown_pieces(body: &str, parsed: &ParsedPage, symbol: &str) -> Vec<Range<usize>> {
    let listed = parse_members(&parsed.members_raw);
    let members: BTreeSet<&str> = listed.iter().map(|m| m.id.as_str()).collect();
    let known = |id: &str| id == symbol || members.contains(id);
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let parts = page_parts(&lines, &known);
    let orphans = orphan_lines(&lines, &parts);

    let mut pieces: Vec<Range<usize>> = Vec::new();
    let mut keep = |at: Range<usize>| match pieces.last_mut() {
        Some(last) if last.end == at.start => last.end = at.end,
        _ => pieces.push(at),
    };
    let mut start = 0;
    let mut at_top = true;
    let mut lost = false;
    for (i, full) in lines.iter().enumerate() {
        let at = start..start + full.len();
        start = at.end;
        let line = full.trim_end();
        if orphans[i] {
            at_top = false;
            continue;
        }
        match parts[i] {
            Part::Generated(name) | Part::Human(name) => {
                at_top = false;
                // The text of a note, up to the marks.
                let mut inner = at.clone();
                let word = if matches!(parts[i], Part::Human(_)) {
                    "HUMAN"
                } else {
                    "GENERATED"
                };
                // Text beside a mark, on its line.
                let first = i == 0 || parts[i - 1] != parts[i];
                let begin_mark = format!("<!-- BEGIN {word}: {name} -->");
                if let Some(p) = line.find(&begin_mark).filter(|_| first) {
                    if !is_blank(&line[..p]) {
                        keep(at.start..at.start + p);
                    }
                    inner.start = at.start + p + begin_mark.len();
                }
                if first {
                    let shown = parsed.human_at.get(name).map(|at| at.start);
                    lost = matches!(parts[i], Part::Human(_))
                        && !(known(name) && shown == Some(inner.start));
                }
                let end_mark = format!("<!-- END {word}: {name} -->");
                let end = line.find(&end_mark);
                if let Some(p) = end {
                    inner.end = at.start + p;
                }
                if lost && inner.start < inner.end {
                    keep(inner);
                }
                if let Some(from) = end.map(|p| p + end_mark.len()) {
                    if !is_blank(&line[from..]) {
                        keep(at.start + from..at.end);
                    }
                }
            }
            Part::Code => {
                at_top = false;
                keep(at);
            }
            Part::Comment => {
                at_top &= is_blank(line);
                keep(at);
            }
            Part::Text => {
                let title = at_top && line.starts_with("# ");
                at_top &= is_blank(line);
                let layout = title
                    || matches!(
                        line,
                        "## Members" | "## Member Documentation" | "## Nested Types"
                    )
                    || line
                        .strip_prefix("### ")
                        .is_some_and(|id| members.contains(id));
                if !layout {
                    keep(at);
                }
            }
        }
    }
    pieces.retain(|at| !is_blank(&body[at.clone()]));
    pieces
}

/// Every API symbol title for the sidebar filter script.
pub fn api_filter_titles(registry: &ApiRegistry, graph: &Graph) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for id in registry.page_ids() {
        if let Some(n) = graph.nodes.get(id) {
            out.push((n.title.clone(), id.clone()));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    out
}

fn meta_html(
    plan: &BuildPlan,
    node: &Node,
    top_sym: Option<&Symbol>,
    registry: &ApiRegistry,
    page_id: &str,
    page_lang: &str,
) -> String {
    let module = node.meta.get("module").cloned().unwrap_or_default();
    let header = node.meta.get("header").cloned().unwrap_or_default();
    let audience = node.meta.get("audience").cloned().unwrap_or_default();
    let lang = top_sym
        .map(|s| s.language.as_str())
        .filter(|l| !l.is_empty())
        .unwrap_or(page_lang);

    let file_val = if header.is_empty() {
        String::new()
    } else {
        format!("<code>{}</code>", escape_html(&header))
    };
    let mut rows: Vec<(String, String)> = Vec::new();
    if !module.is_empty() {
        rows.push(("Module".to_string(), escape_html(&module)));
    }
    match lang {
        "cpp" | "c++" => {
            if !header.is_empty() {
                rows.push((
                    "Header".to_string(),
                    format!("#include &lt;{}&gt;", escape_html(&header)),
                ));
            }
        }
        "csharp" | "cs" => {
            let ns = top_sym
                .map(|s| csharp_namespace(&s.qualified_name))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    csharp_namespace(node.meta.get("symbol").map(String::as_str).unwrap_or(""))
                });
            if !ns.is_empty() {
                rows.push(("Namespace".to_string(), escape_html(&ns)));
            }
            if !header.is_empty() {
                rows.push(("File".to_string(), file_val.clone()));
            }
        }
        _ => {
            if !header.is_empty() {
                rows.push(("File".to_string(), file_val));
            }
        }
    }
    if !audience.is_empty() {
        rows.push(("Audience".to_string(), escape_html(&audience)));
    }
    if let Some(sym) = top_sym {
        rows.push((
            "Defined in".to_string(),
            format!(
                "<code>{}</code> line {}",
                escape_html(&sym.source.file),
                sym.source.line
            ),
        ));
        if !sym.bases.is_empty() {
            let chain: Vec<String> = sym
                .bases
                .iter()
                .filter(|b| !plan.is_gated_base(b, sym))
                .map(|b| base_link(registry, page_id, &sym.qualified_name, lang, b))
                .collect();
            rows.push(("Inheritance".to_string(), chain.join(" → ")));
        }
        if let Some(dep) = &sym.deprecated {
            if !dep.is_empty() {
                rows.push(("Deprecated".to_string(), escape_html(dep)));
            }
        }
    }
    let mut inner = String::new();
    for (label, val) in rows {
        if val.is_empty() {
            continue;
        }
        inner.push_str(&format!(
            "<div class=\"da-meta-item\"><span class=\"da-meta-label\">{}</span><span class=\"da-meta-value\">{}</span></div>",
            escape_html(&label),
            val
        ));
    }
    format!("<div class=\"da-meta-box\"><div class=\"da-meta-grid\">{inner}</div></div>")
}

fn base_link(
    registry: &ApiRegistry,
    page_id: &str,
    page_symbol: &str,
    page_lang: &str,
    base: &str,
) -> String {
    let bare = base_name(base);
    let type_name = bare.split('<').next().unwrap_or(bare).trim();
    let name = escape_html(bare.trim());
    match registry.resolve(type_name, page_symbol, page_lang) {
        Some(id) => format!(
            "<a href=\"{}\">{name}</a>",
            escape_html(&page_href(page_id, id, None))
        ),
        None => name,
    }
}

/// A base type without access words.
pub fn base_name(base: &str) -> &str {
    let mut name = base.trim();
    while let Some(rest) = ["public ", "protected ", "private ", "virtual "]
        .iter()
        .find_map(|word| name.strip_prefix(word))
    {
        name = rest.trim_start();
    }
    name
}

pub fn api_breadcrumbs(
    registry: &ApiRegistry,
    graph: &Graph,
    page_id: &str,
    current_id: &str,
    site_title: &str,
) -> String {
    let home_href = format!("{}index.html", root_prefix(page_id));
    let api_href = page_href(page_id, &registry.overview_id(), None);
    let mod_title = graph.nodes.get(current_id).map_or("General", module_of);
    let mod_href = escape_html(&page_href(page_id, &registry.module_id(mod_title), None));
    let sym_title = graph
        .nodes
        .get(current_id)
        .map(|n| n.title.as_str())
        .unwrap_or(current_id);
    format!(
        "<nav class=\"da-breadcrumbs\" aria-label=\"Breadcrumb\">\
         <a href=\"{}\">{}</a> <span class=\"da-bc-sep\">/</span> \
         <a href=\"{}\">API Reference</a> <span class=\"da-bc-sep\">/</span> \
         <a href=\"{mod_href}\">{}</a> <span class=\"da-bc-sep\">/</span> \
         {}</nav>",
        escape_html(&home_href),
        escape_html(site_title),
        escape_html(&api_href),
        escape_html(mod_title),
        escape_html(sym_title),
    )
}

pub fn api_nav_entries(registry: &ApiRegistry, graph: &Graph, current_id: &str) -> Vec<NavItem> {
    let current_module = graph
        .nodes
        .get(current_id)
        .filter(|n| n.is_api())
        .map(module_of);
    api_entries(registry, graph, |module| current_module == Some(module))
}

/// The entries of the API group, with the symbols of each module that `open` picks.
pub fn api_entries(
    registry: &ApiRegistry,
    graph: &Graph,
    open: impl Fn(&str) -> bool,
) -> Vec<NavItem> {
    let mut items = vec![NavItem {
        id: registry.overview_id(),
        title: "API Overview".into(),
        children: Vec::new(),
    }];

    for (module, ids) in &registry.by_module {
        let mut children = Vec::new();
        if open(module) {
            for id in ids.iter().take(200) {
                children.push(leaf_api(graph, id));
                let nested = registry.nested_under.get(id);
                children.extend(nested.into_iter().flatten().map(|n| leaf_api(graph, n)));
            }
            if ids.len() > 200 {
                children.push(NavItem {
                    id: registry.module_id(module),
                    title: format!("All symbols of {module}"),
                    children: Vec::new(),
                });
            }
        }
        items.push(NavItem {
            id: registry.module_id(module),
            title: module.clone(),
            children,
        });
    }
    items
}

fn leaf_api(graph: &Graph, id: &str) -> NavItem {
    NavItem {
        id: id.to_string(),
        title: graph
            .nodes
            .get(id)
            .map(|n| n.title.clone())
            .unwrap_or_else(|| id.to_string()),
        children: Vec::new(),
    }
}

pub fn render_api_overview(registry: &ApiRegistry) -> String {
    let mut rows = String::new();
    for (module, ids) in &registry.by_module {
        let count = ids.len();
        let href = page_href(&registry.overview_id(), &registry.module_id(module), None);
        rows.push_str(&format!(
            "<tr><td><a href=\"{}\">{}</a></td><td>{count}</td></tr>",
            escape_html(&href),
            escape_html(module)
        ));
    }
    format!(
        "<table class=\"da-module-overview\"><thead><tr><th>Module</th><th>Symbols</th></tr></thead><tbody>{rows}</tbody></table>"
    )
}

fn language_badge(registry: &ApiRegistry, page_id: &str) -> String {
    if !registry.show_language_badges {
        return String::new();
    }
    format!(
        " <span class=\"da-badge da-lang-badge\">{}</span>",
        escape_html(registry.language_of(page_id))
    )
}

fn list_kind_label(plan: &BuildPlan, n: &Node) -> String {
    if let Some(sym) = plan.symbol(n) {
        if let Some(label) = &sym.kind_label {
            return label.clone();
        }
    }
    n.meta.get("kind").cloned().unwrap_or_default()
}

pub fn render_module_list(plan: &BuildPlan, registry: &ApiRegistry, module: &str) -> String {
    let ids = registry.by_module.get(module).cloned().unwrap_or_default();
    let mut rows = String::new();
    for id in ids {
        let n = &plan.graph.nodes[&id];
        let kind = list_kind_label(plan, n);
        let href = page_href(&registry.module_id(module), &id, None);
        let title = api_display_heading(plan, n);
        let lang_badge = language_badge(registry, &id);
        rows.push_str(&format!(
            "<tr><td><a href=\"{}\">{}{}</a></td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
            escape_html(&href),
            escape_html(&title),
            lang_badge,
            escape_html(&kind),
            escape_html(n.meta.get("audience").unwrap_or(&String::new())),
            escape_html(n.meta.get("header").unwrap_or(&String::new()))
        ));
    }
    format!(
        "<table class=\"da-module-list\"><thead><tr><th>Symbol</th><th>Kind</th><th>Audience</th><th>Header</th></tr></thead><tbody>{rows}</tbody></table>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::graph::Node;

    #[test]
    fn parses_client_members() {
        let body = include_str!("../../tests/fixtures/graph/api/Atlas.Net.Client.md");
        let p = parse_page_body(body, "Atlas::Net::Client");
        let members = parse_members(&p.members_raw);
        assert!(members.len() >= 5);
        assert!(members.iter().any(|m| m.id.contains("Connect")));
        assert!(members
            .iter()
            .all(|m| m.lang == "cpp" && !m.signature.is_empty()));
    }

    #[test]
    fn a_damaged_page_does_not_panic() {
        for text in [
            "<!-- BEGIN HUMAN:",
            "<!-- BEGIN HUMAN: é",
            "<!-- BEGIN GENERATED: members -->\n### A\n```é",
            "<!-- BEGIN GENERATED: members -->\n### A\n```\n<!-- END GENERATED: members -->",
        ] {
            let p = parse_page_body(text, "A");
            parse_members(&p.members_raw);
        }
    }

    #[test]
    fn unknown_section_text_survives_extraction() {
        let body = "# A\n\n<!-- BEGIN GENERATED: signature -->\nx\n<!-- END GENERATED: signature -->\n\nExtra.\n\n## Members\n";
        let at = unknown_pieces(body, &parse_page_body(body, "A"), "A");
        let text: String = at.iter().map(|a| &body[a.clone()]).collect();
        assert_eq!(text.trim(), "Extra.");
    }

    #[test]
    fn badges_hide_when_everything_is_public() {
        let mut cfg = Config::default();
        cfg.audience.levels = vec!["public".into()];
        let mut meta = std::collections::BTreeMap::new();
        meta.insert("audience".into(), "public".into());
        let n = Node {
            id: "api/x".into(),
            title: "x".into(),
            when: String::new(),
            tags: Vec::new(),
            meta,
            links: Vec::new(),
            lines: vec![],
            sections: Vec::new(),
        };
        let html = badges_html(&cfg, &n, false);
        assert!(!html.contains("da-badge-public"));
    }

    #[test]
    fn large_module_nav_includes_all_symbols_link() {
        let mut g = Graph::default();
        for i in 0..201 {
            let id = format!("api/M::S{i}");
            let mut meta = std::collections::BTreeMap::new();
            meta.insert("symbol".into(), format!("M::S{i}"));
            meta.insert("module".into(), "M".into());
            g.nodes.insert(
                id.clone(),
                Node {
                    id,
                    title: format!("S{i}"),
                    when: String::new(),
                    tags: Vec::new(),
                    meta,
                    links: Vec::new(),
                    lines: vec![],
                    sections: Vec::new(),
                },
            );
        }
        let r = ApiRegistry::build(&g, BTreeMap::new());
        let items = api_nav_entries(&r, &g, "api/M::S0");
        let m = items.iter().find(|x| x.title == "M").expect("module");
        assert!(m.children.iter().any(|c| c.title == "All symbols of M"));
    }

    #[test]
    fn counts_pages_with_orphan_lists() {
        let mut g = Graph::default();
        g.nodes.insert(
            "api/A".into(),
            Node {
                id: "api/A".into(),
                title: "A".into(),
                when: String::new(),
                tags: Vec::new(),
                meta: [("symbol".into(), "A".into())].into_iter().collect(),
                links: Vec::new(),
                lines: vec!["## Orphaned Symbols".into(), "- removed".into()],
                sections: Vec::new(),
            },
        );
        let plan = crate::site::fixture_plan(&std::env::temp_dir().join("docatlas-orphan-count"));
        let mut plan = plan;
        plan.graph = g;
        plan.visible = ["api/A".into()].into_iter().collect();
        assert_eq!(count_pages_with_orphans(&plan), 1);
    }

    #[test]
    fn resolve_finds_csharp_types_in_the_same_namespace() {
        let mut langs = BTreeMap::new();
        langs.insert("api/Atlas.Demo.Point".into(), "csharp".into());
        langs.insert("api/Atlas.Demo.PagedList_1".into(), "csharp".into());
        let mut g = Graph::default();
        for (id, sym) in [
            ("api/Atlas.Demo.Point", "Atlas.Demo.Point"),
            ("api/Atlas.Demo.PagedList_1", "Atlas.Demo.PagedList`1"),
        ] {
            let mut meta = BTreeMap::new();
            meta.insert("symbol".into(), sym.into());
            g.nodes.insert(
                id.into(),
                Node {
                    id: id.into(),
                    title: sym.into(),
                    when: String::new(),
                    tags: Vec::new(),
                    meta,
                    links: Vec::new(),
                    lines: vec![],
                    sections: Vec::new(),
                },
            );
        }
        let r = ApiRegistry::build(&g, langs);
        let target = r
            .resolve("Point", "Atlas.Demo.PagedList`1", "csharp")
            .expect("sibling type");
        assert_eq!(target, "api/Atlas.Demo.Point");
    }

    #[test]
    fn a_fence_in_a_comment_does_not_start_a_member() {
        let raw = "### A\n\n````cpp\nint a;\n````\n\nText:\n\n```text\n### B\n```";
        let m = parse_members(raw);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].signature, "int a;");
        assert!(m[0].comment.ends_with("### B\n```"), "{}", m[0].comment);
    }
}
