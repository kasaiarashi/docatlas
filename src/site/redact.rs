//! Takes the references to left out pages out of the markdown of the pages that stay, before any
//! output reads it, and finds the names that only the author can remove.
//! Contract: docs/design/site.md §Audience gating.

use crate::graph::{
    blank_inline_code, parse_node, resolve_rel, slugify, Fence, Graph, LinkRef, Node, Section,
};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Stands in the markdown where `gated_links = "mark"` puts its label.
pub const MARK: char = '\u{E000}';
pub const MARK_HTML: &str = "<span class=\"da-gated\">not in this edition</span>";
/// Stands for a removed part, so that the parser reads the same blocks as before. `clear` takes it
/// and the neutral markup around `INNER` out of each output.
const HOLD: char = '\u{E001}';
/// `HOLD` inside markup of ours: an HTML comment, a neutral tag (`<img x=I>`) or a neutral
/// definition (`[I]: I`). The text of the author can stand beside a bare `HOLD`, never in front of or
/// behind this one.
const INNER: char = '\u{E002}';

/// `text`, or the HTML made from it, without the placeholders.
pub fn clear(text: &str) -> String {
    without_placeholders(text, false)
}

/// `quotes`: keep the quote marks between the lines of a placeholder, for text that is still
/// markdown. In HTML they would show.
fn without_placeholders(text: &str, quotes: bool) -> String {
    if !text.contains([HOLD, INNER]) {
        return text.to_string();
    }
    // First each placeholder becomes the bare character.
    let mut bare = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(start) = text[at..].find(['<', '&', '[']).map(|p| at + p) {
        bare.push_str(&text[at..start]);
        at = start + 1;
        match placeholder(&text[start..], quotes) {
            Some((len, kept)) => {
                bare.push_str(&kept);
                at = start + len;
            }
            None => bare.push_str(&text[start..at]),
        }
    }
    bare.push_str(&text[at..]);
    // Parts of a comment or tag that a callout or the parser took apart.
    for part in [
        "x=\u{E002}",
        "<!--\u{E002}",
        "\u{E002}-->",
        "&lt;!--\u{E002}",
        "\u{E002}--&gt;",
    ] {
        bare = bare.replace(part, "\u{E001}");
    }
    // A removed part can be all that a paragraph had.
    let mut out = String::with_capacity(bare.len());
    let mut rest = bare.as_str();
    while let Some(start) = rest.find("<p>") {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let inner = &rest[3..];
        let end = inner
            .find(|c: char| c != HOLD && c != INNER && !c.is_whitespace())
            .unwrap_or(inner.len());
        if inner[..end].contains([HOLD, INNER]) && inner[end..].starts_with("</p>") {
            rest = &inner[end + 4..];
            rest = rest.strip_prefix('\n').unwrap_or(rest);
        } else {
            out.push_str("<p>");
            rest = inner;
        }
    }
    out.push_str(rest);
    out.retain(|c| c != HOLD && c != INNER);
    out
}

/// The length of the comment, tag or definition at the start of `text` when it is a placeholder,
/// and what stays of it: its line ends and its label. The text can be escaped for HTML.
fn placeholder(text: &str, quotes: bool) -> Option<(usize, String)> {
    let after = |at: usize, options: &[&str]| {
        options
            .iter()
            .find(|o| text[at..].starts_with(**o))
            .map(|o| at + o.len())
    };
    let (mut at, item, ends): (usize, &str, &[&str]) =
        if let Some(at) = after(0, &["<!--", "&lt;!--"]) {
            (at, "", &["-->", "--&gt;"])
        } else if let Some(at) = after(0, &["<", "&lt;"]) {
            let name = text[at..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .filter(|len| *len > 0)?;
            (at + name, "x=", &[">", "&gt;"])
        } else {
            (after(0, &["["])?, "", &["]: \u{E002}"])
        };
    let mut kept = String::from(HOLD);
    let mut first = true;
    loop {
        // The space in front of an attribute, or a line end with the quote marks behind it.
        let gap = &text[at..];
        let mut len = gap.len() - gap.trim_start_matches([' ', '\t', '\r']).len();
        if gap[len..].starts_with('\n') {
            len += 1;
            kept.push('\n');
            let marks = quote_marks(&gap[len..]);
            if quotes {
                kept.push_str(&gap[len..len + marks]);
            }
            let item = gap[len + marks..].starts_with(&format!("{item}{INNER}"));
            // A ">" alone on its line can be the end of the tag.
            if let Some(end) = gap[len..len + marks].rfind('>').filter(|_| !item && !first) {
                if quotes {
                    kept.truncate(kept.len() - (marks - end));
                }
                return (ends[0] == ">").then_some((at + len + end + 1, kept));
            }
            len += marks;
        } else if !first {
            len = 0;
        }
        let Some(next) = after(at + len, &[&format!("{item}{INNER}")]) else {
            if first {
                return None;
            }
            return after(at + len, ends).map(|end| (end, kept));
        };
        at = next;
        first = false;
        if text[at..].starts_with(MARK) {
            kept.push(MARK);
            at += MARK.len_utf8();
        }
    }
}

/// The lines of a removed part, each with its quote marks and `item`. An empty line stays empty.
/// `depth`: the number of quotes around the part; a further ">" belongs to the part.
fn held_lines(removed: &str, item: &str, depth: usize) -> String {
    let mut out = String::new();
    for (i, line) in removed.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            out.push_str(&line[..marks_to(line, depth)]);
        }
        if i == 0 || marks_to(line, depth) < line.trim_end().len() {
            out.push_str(item);
        }
    }
    out
}

/// What stands for a removed tag. `html`: the parser reads it as HTML, not as text. Then a tag with
/// the same name and the same lines opens the same kind of block; an end tag cannot have an
/// attribute, but a start tag is of the same kind.
fn neutral_tag(tag: &str, name: &str, html: bool, depth: usize, label: &str) -> String {
    let name = name.trim_start_matches('/');
    // In text, a ">" at the start of a line is a quote, not the end of a tag.
    let depth = if html { depth } else { usize::MAX };
    let empty_line = tag
        .split('\n')
        .skip(1)
        .any(|l| marks_to(l, depth) == l.len());
    if !html || empty_line || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return format!("{}{label}", held_lines(tag, &HOLD.to_string(), depth));
    }
    let mut out = format!("<{name} x={INNER}{label}");
    for line in tag.split('\n').skip(1) {
        let (marks, rest) = line.split_at(marks_to(line, depth));
        out.push('\n');
        out.push_str(marks);
        if rest.trim_end() != ">" {
            out.push_str("x=");
            out.push(INNER);
        }
    }
    out.push('>');
    out
}

/// What stands for a removed link definition: one that no link uses, with the same lines.
fn neutral_definition(definition: &str) -> String {
    format!(
        "[{}]: {INNER}",
        held_lines(definition, &INNER.to_string(), usize::MAX)
    )
}

/// The characters that mark emphasis. The parser reads them by the characters beside them.
const EMPHASIS: [char; 3] = ['*', '_', '~'];

/// Stands in the middle of a line for a removed `[` or `)`: for the parser, it is also a sign.
const NEUTRAL_SIGN: &str = "<!--\u{E002}-->";

/// What stands in front of `shown`, the text of a removed link that began at `at`. Emphasis directly
/// beside it must stay emphasis. At the start of a line, the text must not begin a block, such as a
/// heading.
fn guard_front(text: &str, at: usize, shown: &str) -> &'static str {
    let line = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let first = text_of_line(&text[line..at]).1.is_empty();
    let marks = shown.trim_start_matches(EMPHASIS);
    let emphasis = marks.len() < shown.len();
    if !first && (emphasis || text[..at].ends_with(EMPHASIS)) {
        NEUTRAL_SIGN
    } else if marks.starts_with(char::is_alphabetic) && !shown.starts_with("~~~") {
        ""
    } else {
        "\u{E001}"
    }
}

/// `shown` with its `label`, as it stands in place of `range`. `tail` follows behind the label.
fn guard_back(text: &str, end: usize, shown: &str, label: &str, tail: &str) -> String {
    let inside = shown.ends_with(EMPHASIS);
    let outside = text[end..].starts_with(EMPHASIS);
    let bare = label.is_empty() && tail.is_empty();
    format!(
        "{}{label}{tail}{}",
        if inside { NEUTRAL_SIGN } else { "" },
        if outside && !(inside && bare) {
            NEUTRAL_SIGN
        } else {
            ""
        }
    )
}

/// `shown` and its label in place of the whole `range`.
fn guarded(text: &str, range: &Range<usize>, shown: &str, label: &str) -> String {
    format!(
        "{}{shown}{}",
        guard_front(text, range.start, shown),
        guard_back(text, range.end, shown, label, "")
    )
}

/// For `[[id]]` without a label: the id must not show.
const NEUTRAL: &str = "another page";

/// What a build knew before the gate took it away.
pub struct Before {
    /// Value of the key `symbol` to the ids of its pages.
    symbols: BTreeMap<String, BTreeSet<String>>,
    /// (page id, slug) of each section.
    anchors: BTreeSet<(String, String)>,
}

impl Before {
    pub fn of(graph: &Graph) -> Before {
        let mut symbols: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut anchors = BTreeSet::new();
        for (id, node) in &graph.nodes {
            if let Some(symbol) = node.meta.get("symbol") {
                symbols
                    .entry(symbol.clone())
                    .or_default()
                    .insert(id.clone());
            }
            for s in &node.sections {
                anchors.insert((id.clone(), s.slug.clone()));
            }
        }
        Before { symbols, anchors }
    }
}

struct Gate<'a> {
    /// The graph after the gate, linked.
    graph: &'a Graph,
    /// Ids of left out pages, in lower case.
    ids: BTreeSet<String>,
    /// Symbol names that only left out pages have.
    symbols: BTreeSet<&'a str>,
    /// Sections that the gate took from pages that stay.
    anchors: BTreeSet<(String, String)>,
    mark: bool,
    /// `[site] base_url` without scheme and last "/", in lower case. Can be empty.
    base: String,
}

/// A link or image that the parser has not closed.
struct Open {
    range: Range<usize>,
    /// The range of its text.
    text: Option<Range<usize>>,
    gated: bool,
    image: bool,
}

/// Rewrites each page of `graph`. The number of lines of a page does not change.
pub fn apply(
    graph: &mut Graph,
    gated: &BTreeSet<String>,
    before: &Before,
    mark: bool,
    base_url: &str,
) {
    let mut anchors = before.anchors.clone();
    for (id, node) in &graph.nodes {
        for s in &node.sections {
            anchors.remove(&(id.clone(), s.slug.clone()));
        }
    }
    anchors.retain(|(id, _)| graph.nodes.contains_key(id));
    if gated.is_empty() && anchors.is_empty() {
        return;
    }
    let gate = Gate {
        graph,
        ids: gated.iter().map(|id| id.to_lowercase()).collect(),
        symbols: before
            .symbols
            .iter()
            .filter(|(_, ids)| ids.iter().all(|id| gated.contains(id)))
            .map(|(name, _)| name.as_str())
            .collect(),
        anchors,
        mark,
        base: without_scheme(base_url)
            .trim_end_matches('/')
            .to_ascii_lowercase(),
    };
    let changed: Vec<Node> = graph
        .nodes
        .values()
        .filter_map(|node| gate.node(node))
        .collect();
    for node in changed {
        graph.nodes.insert(node.id.clone(), node);
    }
}

impl Gate<'_> {
    /// The page with its references removed, or `None` when it has none.
    fn node(&self, node: &Node) -> Option<Node> {
        let mut new = node.clone();
        let mut changed = false;
        if !node.lines.is_empty() {
            let text = node.lines.join("\n");
            let out = self.stable(&node.id, &text);
            if out != text {
                changed = true;
                new.lines = out.split('\n').map(str::to_string).collect();
                rename_sections(&mut new.sections, &node.lines, &new.lines);
            }
        }
        // Titles and short texts take no label.
        let mut short = |value: &mut String| {
            let out = clear(&self.text(&node.id, value).replace(MARK, ""));
            if out != *value {
                changed = true;
                *value = out;
            }
        };
        short(&mut new.title);
        short(&mut new.when);
        for key in ["nav_title", "description"] {
            if let Some(value) = new.meta.get_mut(key) {
                short(value);
            }
        }
        new.tags.iter_mut().for_each(&mut short);
        if new.title.is_empty() && !node.title.is_empty() {
            new.title = node.id.clone();
        }
        changed.then_some(new)
    }

    /// True when the address `dest` on the page `from` names something that the build leaves out.
    fn address(&self, from: &str, dest: &str) -> bool {
        let dest = dest.trim().trim_start_matches('<').trim_end_matches('>');
        if let Some(rest) = self.own_address(dest) {
            // An address can have the name of a version in front of the id.
            let below = rest[1..].find('/').map(|p| &rest[p + 1..]);
            return std::iter::once(rest)
                .chain(below)
                .any(|path| self.local_address(from, path));
        }
        self.local_address(from, dest)
    }

    /// `address` for a path that is not an address of this site with its host or `base_url` path.
    fn local_address(&self, from: &str, dest: &str) -> bool {
        if dest.contains("://") || dest.starts_with("mailto:") {
            return false;
        }
        let (path, anchor) = dest.split_once('#').unwrap_or((dest, ""));
        let path = percent_decode(path.split('?').next().unwrap_or_default());
        let anchor = percent_decode(anchor);
        if path.is_empty() {
            return self.anchors.contains(&(from.to_string(), anchor));
        }
        let stem = [".md", ".html"]
            .iter()
            .find_map(|end| {
                let at = path.len().checked_sub(end.len())?;
                path.get(at..)?
                    .eq_ignore_ascii_case(end)
                    .then(|| &path[..at])
            })
            .unwrap_or(&path);
        let ids = [resolve_rel(from, stem), stem.to_string()];
        if let Some(id) = ids.iter().find(|id| self.graph.nodes.contains_key(*id)) {
            return self.anchors.contains(&(id.clone(), anchor));
        }
        ids.iter()
            .any(|id| self.ids.contains(&id.to_lowercase()) || self.symbols.contains(id.as_str()))
    }

    /// The path, from "/", of an address of this site: an absolute one, or one from the root that
    /// starts with the path of `base_url`.
    fn own_address<'d>(&self, dest: &'d str) -> Option<&'d str> {
        let (dest, base) = if dest.contains("://") || dest.starts_with("//") {
            (without_scheme(dest), self.base.as_str())
        } else if dest.starts_with('/') {
            let path = self.base.find('/').map_or("", |at| &self.base[at..]);
            (dest, path)
        } else {
            return None;
        };
        if base.is_empty() {
            return None;
        }
        let head = dest.get(..base.len())?;
        let rest = &dest[base.len()..];
        (head.eq_ignore_ascii_case(base) && rest.starts_with('/')).then_some(rest)
    }

    /// True when `[[target]]` names a left out page.
    fn wiki(&self, target: &str) -> bool {
        let (id, anchor) = target.split_once('#').unwrap_or((target, ""));
        let id = id.trim().trim_end_matches(".md");
        let link = LinkRef {
            rel_id: id.to_string(),
            raw: id.to_string(),
        };
        match self.graph.resolve(&link) {
            Some(found) => self
                .anchors
                .contains(&(found.to_string(), anchor.to_string())),
            None => self.ids.contains(&id.to_lowercase()) || self.symbols.contains(id),
        }
    }

    /// What a reference without a text of its own shows.
    fn nameless(&self) -> &'static str {
        if self.mark {
            "\u{E000}"
        } else {
            NEUTRAL
        }
    }

    fn label(&self) -> String {
        if self.mark {
            MARK.to_string()
        } else {
            String::new()
        }
    }

    /// `text` until it does not change: a reference that was code can be live after a change of the
    /// text around it. Each pass removes a reference, so this ends.
    fn stable(&self, from: &str, text: &str) -> String {
        let mut out = self.text(from, text);
        if out != text {
            loop {
                let next = self.text(from, &out);
                if next == out {
                    break;
                }
                out = next;
            }
        }
        out
    }

    fn text(&self, from: &str, text: &str) -> String {
        let mut parser = Parser::new_ext(text, options()).into_offset_iter();
        let definitions: Vec<(Range<usize>, String)> = parser
            .reference_definitions()
            .iter()
            .map(|(_, def)| (def.span.clone(), def.dest.to_string()))
            .collect();
        let mut code: Vec<Range<usize>> = Vec::new();
        let mut html: Vec<Range<usize>> = Vec::new();
        let mut plain: Vec<Range<usize>> = Vec::new();
        let mut open: Vec<Open> = Vec::new();
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for (event, range) in parser.by_ref() {
            if matches!(event, Event::End(TagEnd::Link | TagEnd::Image)) {
                let Some(link) = open.pop() else {
                    continue;
                };
                if link.gated {
                    // A label in the text of an image would be a part of its attribute.
                    let label = if open.iter().any(|o| o.image) {
                        String::new()
                    } else {
                        self.label()
                    };
                    let inner = link.text.unwrap_or(link.range.start..link.range.start);
                    unlink(text, link.range, inner, link.image, &label, &mut edits);
                }
                continue;
            }
            if let Some(Open { text: inner, .. }) = open.last_mut() {
                let start = inner
                    .as_ref()
                    .map_or(range.start, |t| t.start.min(range.start));
                let end = inner.as_ref().map_or(range.end, |t| t.end.max(range.end));
                *inner = Some(start..end);
            }
            match event {
                Event::Start(Tag::Link {
                    link_type: LinkType::Autolink,
                    ref dest_url,
                    ..
                }) if self.address(from, dest_url) => {
                    // The text of such a link is the address itself.
                    let shown = guarded(text, &range, self.nameless(), "");
                    edits.push((range.clone(), shown));
                    open.push(Open {
                        gated: false,
                        image: false,
                        range,
                        text: None,
                    })
                }
                Event::Start(Tag::Link { ref dest_url, .. } | Tag::Image { ref dest_url, .. }) => {
                    open.push(Open {
                        gated: self.address(from, dest_url),
                        image: matches!(event, Event::Start(Tag::Image { .. })),
                        range,
                        text: None,
                    })
                }
                Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => code.push(range),
                Event::Html(_) | Event::InlineHtml(_) => html.push(range),
                Event::Text(_) => plain.push(range),
                _ => {}
            }
        }
        let in_code = |at: usize| code.iter().any(|c| c.contains(&at));
        for (span, dest) in definitions {
            if self.address(from, &dest) {
                let end = span.start + text[span.clone()].trim_end().len();
                let held = neutral_definition(&text[span.start..end]);
                edits.push((span.start..end, held));
            }
        }
        self.wiki_links(text, &code, &mut edits);
        let in_html = |at: usize| html.iter().any(|h| h.contains(&at));
        self.tags(from, text, &in_code, &in_html, &mut edits);
        let shown = |at: usize| in_html(at) || plain.iter().any(|t| t.contains(&at));
        self.leftovers(from, text, &in_code, &shown, &mut edits);
        replace(text, edits)
    }

    fn wiki_links(
        &self,
        text: &str,
        code: &[Range<usize>],
        edits: &mut Vec<(Range<usize>, String)>,
    ) {
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            // Blank inline code has the same length as the line.
            let clear = blank_inline_code(line);
            let mut at = 0;
            while let Some(open) = clear[at..].find("[[").map(|p| at + p) {
                let Some(close) = clear[open..].find("]]").map(|p| open + p) else {
                    break;
                };
                at = close + 2;
                if code.iter().any(|c| c.contains(&(start + open))) {
                    continue;
                }
                let inner = &line[open + 2..close];
                let (target, label) = match inner.split_once('|') {
                    Some((t, l)) => (t.trim(), Some(l.trim())),
                    None => (inner.trim(), None),
                };
                if self.wiki(target) {
                    let range = start + open..start + close + 2;
                    let shown = match label {
                        Some(label) => guarded(text, &range, label, &self.label()),
                        None => guarded(text, &range, self.nameless(), ""),
                    };
                    edits.push((range, shown));
                }
            }
            start += line.len();
        }
    }

    /// Raw HTML: a link loses its tags, any other element its whole tag.
    fn tags(
        &self,
        from: &str,
        text: &str,
        in_code: &dyn Fn(usize) -> bool,
        in_html: &dyn Fn(usize) -> bool,
        edits: &mut Vec<(Range<usize>, String)>,
    ) {
        for tag in html_tags(text) {
            if in_code(tag.range.start) {
                continue;
            }
            let gated = tag.attributes.iter().any(|(name, value)| {
                let value = decode_references(&text[value.clone()]);
                match name.as_str() {
                    "href" | "src" | "data" | "poster" | "action" | "formaction" | "xlink:href" => {
                        self.address(from, &value)
                    }
                    // Addresses with a size each, with commas between them.
                    "srcset" => value
                        .split(',')
                        .filter_map(|part| part.split_whitespace().next())
                        .any(|dest| self.address(from, dest)),
                    _ => false,
                }
            });
            if !gated {
                continue;
            }
            let label = self.label();
            let neutral = |range: &Range<usize>, name: &str, label: &str| {
                let depth = quotes_before(text, range.start);
                neutral_tag(
                    &text[range.clone()],
                    name,
                    in_html(range.start),
                    depth,
                    label,
                )
            };
            if tag.name != "a" {
                let held = neutral(&tag.range, &tag.name, &label);
                edits.push((tag.range, held));
                continue;
            }
            let end = tag.range.end;
            let held = neutral(&tag.range, "a", "");
            edits.push((tag.range, held));
            let close = html_tags(&text[end..])
                .into_iter()
                .find(|t| t.name == "/a" && !in_code(end + t.range.start));
            if let Some(close) = close {
                let close = end + close.range.start..end + close.range.end;
                let held = neutral(&close, "a", &label);
                edits.push((close, held));
            }
        }
    }

    /// What the parser saw as plain text but a reader still sees: links in HTML blocks, broken
    /// links and repeated definitions.
    fn leftovers(
        &self,
        from: &str,
        text: &str,
        in_code: &dyn Fn(usize) -> bool,
        shown: &dyn Fn(usize) -> bool,
        edits: &mut Vec<(Range<usize>, String)>,
    ) {
        for (at, _) in text.match_indices("](") {
            let Some(end) = text[at + 2..].find([')', '\n']) else {
                continue;
            };
            let end = at + 2 + end;
            let dest = text[at + 2..end].split_whitespace().next().unwrap_or("");
            if !in_code(at) && text[end..].starts_with(')') && self.address(from, dest) {
                edits.push((at..end + 1, "]".to_string()));
            }
        }
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let bare = line.trim_start_matches([' ', '>']);
            if let Some((label, rest)) = bare.strip_prefix('[').and_then(|l| l.split_once("]:")) {
                let dest = rest.split_whitespace().next().unwrap_or("");
                // The mark of a callout can stand in front of it.
                let skipped = label.rfind('[').map_or(0, |p| p + 1);
                let from_mark = start + (line.len() - bare.len()) + skipped;
                if !in_code(from_mark) && self.address(from, dest) {
                    let end = start + line.trim_end().len();
                    let held = if shown(from_mark) {
                        HOLD.to_string()
                    } else {
                        neutral_definition(&text[from_mark..end])
                    };
                    edits.push((from_mark..end, held));
                }
            }
            start += line.len();
        }
    }
}

fn without_scheme(address: &str) -> &str {
    address.split_once("//").map_or(address, |(_, rest)| rest)
}

/// The value of an attribute as a browser reads it, for the references that can stand in an
/// address.
pub fn decode_references(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match reference(rest) {
            Some((found, len)) => {
                out.push(found);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.retain(|c| !matches!(c, '\t' | '\n' | '\r'));
    out
}

/// The character and the length of the reference at the start of `text`.
fn reference(text: &str) -> Option<(char, usize)> {
    if let Some(number) = text.strip_prefix("&#") {
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        let len = digits
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(digits.len());
        let found = char::from_u32(u32::from_str_radix(&digits[..len], radix).ok()?)?;
        let end = text.len() - digits.len() + len;
        return Some((found, end + usize::from(text[end..].starts_with(';'))));
    }
    [
        ("&amp;", '&'),
        ("&period;", '.'),
        ("&sol;", '/'),
        ("&num;", '#'),
        ("&quest;", '?'),
        ("&colon;", ':'),
        ("&lowbar;", '_'),
        ("&percnt;", '%'),
    ]
    .iter()
    .find(|(name, _)| text.starts_with(name))
    .map(|(name, found)| (*found, name.len()))
}

/// Takes the HTML comments of the authors out of each page, so that no output has them. The marks
/// of the page format stay, and so does a comment in code. The number of lines does not change,
/// and a placeholder stands where the comment is a part of the block structure.
pub fn strip_comments(graph: &mut Graph) {
    for node in graph.nodes.values_mut() {
        let api = node.is_api();
        let text = node.lines.join("\n");
        if text.contains("<!--") {
            let out = hold_comments(&text, api);
            if out != text {
                let new: Vec<String> = out.split('\n').map(str::to_string).collect();
                // A heading inside a comment is no section.
                node.sections
                    .retain(|s| new[s.start].trim_start().starts_with('#'));
                rename_sections(&mut node.sections, &node.lines, &new);
                node.lines = new;
            }
        }
        let short = |value: &mut String| {
            if value.contains("<!--") {
                *value = without_comments(value, false).trim().to_string();
            }
        };
        short(&mut node.title);
        short(&mut node.when);
        for key in ["nav_title", "description"] {
            if let Some(value) = node.meta.get_mut(key) {
                short(value);
            }
        }
    }
}

/// `text` without comments, for a title or another short text.
fn without_comments(text: &str, api: bool) -> String {
    without_placeholders(&hold_comments(text, api), true)
}

/// `text` with placeholders for its comments. On an API page a comment cannot go over a mark of
/// the page format.
fn hold_comments(text: &str, api: bool) -> String {
    let marks = if api { page_marks(text) } else { Vec::new() };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for mark in marks {
        strip_part(&text[at..mark.start], &mut out);
        out.push_str(&text[mark.clone()]);
        at = mark.end;
    }
    strip_part(&text[at..], &mut out);
    out
}

/// The comments with an end in the text of an API page, as `strip_comments` takes them out.
pub fn closed_comments(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    let end = text.len();
    for mark in page_marks(text)
        .into_iter()
        .chain(std::iter::once(end..end))
    {
        for (open, close) in comments(&text[at..mark.start]) {
            found.extend(close.map(|close| at + open..at + close));
        }
        at = mark.end;
    }
    found
}

/// The lines of an API page that are a mark of the page format.
fn page_marks(text: &str) -> Vec<Range<usize>> {
    let mut marks: Vec<Range<usize>> = Vec::new();
    let mut fence = Fence::default();
    // The end mark of the open note: a note can have a fence without an end.
    let mut note: Option<String> = None;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        let is_mark = if let Some(end) = &note {
            bare == end
        } else {
            !fence.is_code(bare)
                && bare.ends_with(" -->")
                && [
                    "<!-- BEGIN GENERATED: ",
                    "<!-- END GENERATED: ",
                    "<!-- BEGIN HUMAN: ",
                    "<!-- END HUMAN: ",
                ]
                .iter()
                .any(|mark| bare.starts_with(mark))
        };
        if is_mark {
            marks.push(start..start + line.len());
            note = bare
                .strip_prefix("<!-- BEGIN HUMAN: ")
                .map(|id| format!("<!-- END HUMAN: {id}"));
            fence = Fence::default();
        }
        start += line.len();
    }
    marks
}

/// Where each comment outside code starts, and where it ends when it has an end.
pub fn comments(text: &str) -> Vec<(usize, Option<usize>)> {
    let mut found = Vec::new();
    if !text.contains("<!--") {
        return found;
    }
    let code: Vec<Range<usize>> = Parser::new_ext(text, options())
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Start(Tag::CodeBlock(_)) | Event::Code(_)))
        .map(|(_, range)| range)
        .collect();
    let mut from = 0;
    while let Some(open) = text[from..].find("<!--").map(|p| from + p) {
        from = open + 4;
        let escaped = text[..open]
            .bytes()
            .rev()
            .take_while(|b| *b == b'\\')
            .count()
            % 2
            == 1;
        if escaped || code.iter().any(|c| c.contains(&open)) {
            continue;
        }
        let end = text[open + 2..].find("-->").map(|p| open + 2 + p + 3);
        found.push((open, end));
        from = end.unwrap_or(from);
    }
    found
}

fn strip_part(text: &str, out: &mut String) {
    let mut at = 0;
    for (open, end) in comments(text) {
        // A comment without an end in front of this one took the rest.
        if open < at {
            break;
        }
        let line = text[..open].rfind('\n').map_or(0, |p| p + 1);
        let end = match end {
            Some(end) => end,
            // At the start of a line, a comment without an end hides all that follows.
            None if quote_marks(&text[line..]) == open - line => text.len(),
            None => continue,
        };
        out.push_str(&text[at..open]);
        let removed = &text[open..end];
        // In the middle of a text line, nothing has to stay.
        if removed.contains('\n') || !text[line..open].contains(char::is_alphanumeric) {
            out.push_str(&held_comment(removed));
        }
        at = end;
    }
    out.push_str(&text[at..]);
}

/// The comment `removed` with a placeholder in place of each of its lines, so that the parser
/// reads the same blocks.
fn held_comment(removed: &str) -> String {
    let closed = removed.len() >= 5 && removed.ends_with("-->");
    let lines: Vec<&str> = removed.split('\n').collect();
    let mut out = format!("<!--{INNER}");
    for (i, line) in lines.iter().enumerate().skip(1) {
        out.push('\n');
        out.push_str(&line[..quote_marks(line)]);
        // The empty line behind a comment without an end stays empty.
        if closed || i + 1 < lines.len() {
            out.push(INNER);
        }
    }
    if closed {
        out.push_str("-->");
    }
    out
}

/// The number of quote marks in front of the part at `at`, also behind the mark of a list item.
fn quotes_before(text: &str, at: usize) -> usize {
    let line = text[..at].rfind('\n').map_or(0, |p| p + 1);
    text_of_line(&text[line..at]).0
}

/// The number of quote marks at the start of a line, and what stands behind them and behind the
/// marks of list items.
fn text_of_line(line: &str) -> (usize, &str) {
    let mut rest = line.trim_start_matches([' ', '\t']);
    let mut depth = 0;
    loop {
        let after = if let Some(after) = rest.strip_prefix('>') {
            depth += 1;
            after
        } else {
            // The mark of a list item has a space behind it. The ">" of "-->" is no quote.
            let number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            let mark = if number.len() < rest.len() {
                number.strip_prefix(['.', ')'])
            } else {
                rest.strip_prefix(['-', '+', '*'])
            };
            match mark.filter(|m| m.starts_with([' ', '\t'])) {
                Some(after) => after,
                None => return (depth, rest),
            }
        };
        rest = after.trim_start_matches([' ', '\t']);
    }
}

/// `quote_marks` with at most `depth` marks.
fn marks_to(line: &str, depth: usize) -> usize {
    let mut left = depth;
    line.find(|c: char| {
        let mark = c == '>' && left > 0;
        left -= usize::from(mark);
        !(mark || c == ' ' || c == '\t')
    })
    .unwrap_or(line.len())
}

/// The length of the quote marks and the space at the start of a line.
fn quote_marks(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t', '>']).len()
}

/// Keeps the text of a link and removes the rest. The text moves to one line, so that the title of
/// a callout keeps it whole; the lines that this takes follow behind it.
fn unlink(
    text: &str,
    link: Range<usize>,
    inner: Range<usize>,
    image: bool,
    label: &str,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let last = text[..link.end].rfind('\n').map_or(0, |p| p + 1);
    let prefix = &text[last..last + quote_marks(&text[last..])];
    let lines = text[link.clone()].matches('\n').count();
    for (at, _) in text[inner.clone()].match_indices('\n') {
        let at = inner.start + at;
        edits.push((
            at..at + 1 + quote_marks(&text[at + 1..inner.end]),
            " ".into(),
        ));
    }
    let tail = format!("\n{prefix}{HOLD}").repeat(lines);
    // "![a](x)" without a text has no range for it.
    if inner.is_empty() || (image && inner.start < link.start + 2) {
        let front = guard_front(text, link.start, "");
        let back = guard_back(text, link.end, "", label, &tail);
        // One sign is enough when nothing stands between the two.
        let new = if front == back {
            back
        } else {
            format!("{front}{back}")
        };
        edits.push((link, new));
    } else {
        let shown = &text[inner.clone()];
        edits.push((
            link.start..inner.start,
            guard_front(text, link.start, shown).into(),
        ));
        let back = guard_back(text, link.end, shown, label, &tail);
        edits.push((inner.end..link.end, back));
    }
}

/// Applies the edits in the order of the text. An edit inside an earlier one has no effect.
fn replace(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new) in edits {
        if range.start >= at {
            out.push_str(&text[at..range.start]);
            out.push_str(&new);
            at = range.end;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// A heading of only signs (`## !!!`) has an empty slug in the graph. In the site it needs an address.
pub fn name_empty_sections(graph: &mut Graph) {
    for node in graph.nodes.values_mut() {
        let nameless: Vec<usize> = (0..node.sections.len())
            .filter(|i| slugify(&node.sections[*i].heading).is_empty())
            .collect();
        rename_slugs(&mut node.sections, &nameless);
    }
}

/// Gives a section with a changed heading the heading and slug of the new text.
fn rename_sections(sections: &mut [Section], old: &[String], new: &[String]) {
    let changed: Vec<usize> = (0..sections.len())
        .filter(|i| old[sections[*i].start] != new[sections[*i].start])
        .collect();
    for i in &changed {
        let line = new[sections[*i].start].trim_start();
        let heading = clear(line.trim_start_matches('#')).replace(MARK, "");
        sections[*i].heading = heading.trim().to_string();
    }
    rename_slugs(sections, &changed);
}

/// New slugs for the sections `changed`, from their headings. A heading with nothing to make a slug
/// from gets `section`. A slug that another section has gets a number.
fn rename_slugs(sections: &mut [Section], changed: &[usize]) {
    if changed.is_empty() {
        return;
    }
    let mut used: BTreeSet<String> = sections.iter().map(|s| s.slug.clone()).collect();
    // The last number of each slug, so that many equal headings take no time.
    let mut last: HashMap<String, usize> = HashMap::new();
    for &i in changed {
        used.remove(&sections[i].slug);
        let base = match slugify(&sections[i].heading) {
            slug if slug.is_empty() => "section".to_string(),
            slug => slug,
        };
        let n = last.entry(base.clone()).or_insert(0);
        let slug = loop {
            *n += 1;
            let slug = if *n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            if !used.contains(&slug) {
                break slug;
            }
        };
        used.insert(slug.clone());
        sections[i].slug = slug;
    }
}

pub struct HtmlTag {
    pub range: Range<usize>,
    /// Lower case, with "/" in front for an end tag.
    pub name: String,
    /// Lower case name and the range of the value without its quotes.
    pub attributes: Vec<(String, Range<usize>)>,
}

/// The complete tags of `text`. A tag may go over lines, also over lines of a quote.
pub fn html_tags(text: &str) -> Vec<HtmlTag> {
    let bytes = text.as_bytes();
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find('<').map(|p| from + p) {
        from = open + 1;
        let mut at = open + 1;
        // Outside a quote, a ">" at the start of a line ends the tag.
        let mut depth = None;
        let mut skip = |at: &mut usize| {
            let mut left = 0;
            while let Some(&b) = bytes.get(*at) {
                if b == b'\n' {
                    left = *depth.get_or_insert_with(|| quotes_before(text, open));
                } else if b == b'>' && left > 0 {
                    left -= 1;
                } else if !b.is_ascii_whitespace() {
                    break;
                }
                *at += 1;
            }
        };
        let word = |at: &mut usize, stop: &[u8]| {
            let start = *at;
            while bytes
                .get(*at)
                .is_some_and(|b| !b.is_ascii_whitespace() && !stop.contains(b))
            {
                *at += 1;
            }
            start..*at
        };
        let end_tag = bytes.get(at) == Some(&b'/');
        at += usize::from(end_tag);
        if !bytes.get(at).is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        let name = text[word(&mut at, b"/><")].to_ascii_lowercase();
        let mut attributes = Vec::new();
        loop {
            skip(&mut at);
            match bytes.get(at) {
                Some(b'>') => {
                    let name = if end_tag { format!("/{name}") } else { name };
                    tags.push(HtmlTag {
                        range: open..at + 1,
                        name,
                        attributes,
                    });
                    from = at + 1;
                    break;
                }
                Some(b'/') => at += 1,
                Some(b'<') | None => break,
                Some(_) => {
                    // The first character can be any, also "=".
                    let start = at;
                    at += 1;
                    word(&mut at, b"=/><");
                    let attribute = text.get(start..at).unwrap_or_default().to_ascii_lowercase();
                    skip(&mut at);
                    if bytes.get(at) != Some(&b'=') {
                        continue;
                    }
                    at += 1;
                    skip(&mut at);
                    let value = match bytes.get(at) {
                        Some(&quote @ (b'"' | b'\'')) => {
                            let start = at + 1;
                            let Some(len) = bytes[start..].iter().position(|b| *b == quote) else {
                                break;
                            };
                            at = start + len + 1;
                            start..start + len
                        }
                        _ => word(&mut at, b">"),
                    };
                    attributes.push((attribute, value));
                }
            }
        }
    }
    tags
}

pub fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let hex = |b: u8| (b as char).to_digit(16);
        match tail {
            [a, b, more @ ..] if first == b'%' && hex(*a).is_some() && hex(*b).is_some() => {
                bytes.push((hex(*a).unwrap_or(0) * 16 + hex(*b).unwrap_or(0)) as u8);
                rest = more;
            }
            _ => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
}

/// The file of the page `id`. A page can set its id, so the name is not always the file.
pub fn file_of(root: &Path, id: &str) -> PathBuf {
    let direct = root.join(format!("{id}.md"));
    let mut folders = vec![root.to_path_buf()];
    if direct.is_file() {
        return direct;
    }
    while let Some(folder) = folders.pop() {
        for path in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = path.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "md")
                && fs::read_to_string(&path).is_ok_and(|t| parse_node(root, &path, &t).id == id)
            {
                return path;
            }
        }
    }
    direct
}

/// One message for each line of a page that stays and names a left out symbol in full. `old` has
/// the lines of each page before `apply`.
pub fn named(
    graph: &Graph,
    old: &BTreeMap<String, Vec<String>>,
    names: &BTreeSet<String>,
) -> Vec<String> {
    let mut found = Vec::new();
    if names.is_empty() {
        return found;
    }
    let names = Names::new(names);
    for (id, node) in &graph.nodes {
        let hits: Vec<(usize, &str)> = node
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| !(line.starts_with("<!--") && line.ends_with("-->")))
            .flat_map(|(i, line)| names.in_line(line).into_iter().map(move |name| (i, name)))
            .collect();
        let mut title = names.in_line(&node.title);
        title.extend(names.in_line(&node.when));
        if hits.is_empty() && title.is_empty() {
            continue;
        }
        let file = file_of(&graph.root, id);
        let source = fs::read_to_string(&file).unwrap_or_default();
        let source: Vec<&str> = source.lines().collect();
        let shown = file.display();
        // The lines of a page are lines of its file, in their order. The gate removes some.
        let mut numbers = Vec::new();
        // Front matter is not a part of the body.
        let front = source.first().is_some_and(|l| l.trim() == "---");
        let end = source.iter().skip(1).position(|l| l.trim() == "---");
        let mut at = end.filter(|_| front).map_or(0, |end| end + 2);
        for line in old.get(id).unwrap_or(&node.lines) {
            let next = source[at.min(source.len())..]
                .iter()
                .position(|l| l == line)
                .map_or(at, |p| at + p);
            numbers.push(next + 1);
            at = next + 1;
        }
        for (i, name) in &hits {
            found.push(format!(
                "{shown}:{}: the text names {name}, which is not in this edition",
                numbers.get(*i).copied().unwrap_or(i + 1)
            ));
        }
        for name in title {
            if !hits.iter().any(|h| h.1 == name) {
                found.push(format!(
                    "{shown}:1: the title or \"when\" names {name}, which is not in this edition"
                ));
            }
        }
    }
    found
}

/// The left out names, so that one pass over a line finds all of them.
struct Names<'a> {
    /// Names of words with "::" or "." between them.
    plain: BTreeSet<&'a str>,
    /// Other names, such as `A::operator==` or `A::~A`, by the plain name that they start with.
    odd: HashMap<&'a str, Vec<&'a str>>,
    /// Names that do not start with a word. There are few, and each is searched alone.
    other: Vec<&'a str>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The ends of the words of the qualified name at the start of `text`, shortest first.
fn word_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut at = 0;
    loop {
        let len = text[at..].find(|c| !is_word(c)).unwrap_or(text.len() - at);
        if len == 0 {
            return ends;
        }
        at += len;
        ends.push(at);
        let rest = &text[at..];
        if rest.starts_with("::") {
            at += 2;
        } else if rest.starts_with('.') {
            at += 1;
        } else {
            return ends;
        }
    }
}

impl<'a> Names<'a> {
    fn new(names: &'a BTreeSet<String>) -> Names<'a> {
        let mut found = Names {
            plain: BTreeSet::new(),
            odd: HashMap::new(),
            other: Vec::new(),
        };
        for name in names {
            match word_ends(name).last() {
                Some(&end) if end == name.len() => {
                    found.plain.insert(name);
                }
                Some(&end) => found.odd.entry(&name[..end]).or_default().push(name),
                None => found.other.push(name),
            }
        }
        found
    }

    /// The names that stand in `line`, each once, in their order. Where a name and a longer one
    /// start at the same place, only the longer one counts.
    fn in_line(&self, line: &str) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::new();
        let mut at = 0;
        while let Some(start) = line[at..].find(is_word).map(|p| at + p) {
            let text = &line[start..];
            let ends = word_ends(text);
            let before = &line[..start];
            at = start + ends.last().copied().unwrap_or(1);
            let longest = ends.iter().rev().find_map(|&end| {
                let head = &text[..end];
                let odd = self.odd.get(head).and_then(|names| {
                    names
                        .iter()
                        .filter(|name| {
                            text.starts_with(**name) && !text[name.len()..].starts_with(is_word)
                        })
                        .max_by_key(|name| name.len())
                });
                odd.or_else(|| self.plain.get(head))
                    .copied()
                    // A name of one word must stand alone: `main` is not in `main.cpp`.
                    .filter(|name| {
                        !name.chars().all(is_word) || stands_alone(before, &text[name.len()..])
                    })
            });
            found.extend(longest);
        }
        found.extend(self.other.iter().filter(|name| has_name(line, name)));
        found
    }
}

/// False when the word between `before` and `after` is a part of a file name, a path or a
/// compound: `main.cpp`, `origin/main`, `main-loop`.
fn stands_alone(before: &str, after: &str) -> bool {
    const FILES: &[&str] = &[
        "c", "cc", "cpp", "cs", "h", "hpp", "inl", "js", "json", "lua", "md", "py", "rs", "sh",
        "toml", "ts", "txt", "xml", "yml",
    ];
    let joins = |c: char| matches!(c, '-' | '/' | '\\');
    let mut left = before.chars().rev();
    if left.next().is_some_and(joins) && left.next().is_some_and(is_word) {
        return false;
    }
    let mut right = after.chars();
    match right.next() {
        Some(c) if joins(c) => !right.next().is_some_and(is_word),
        Some('.') => {
            let end = right.as_str();
            let word = &end[..end.find(|c| !is_word(c)).unwrap_or(end.len())];
            !FILES.contains(&word)
        }
        _ => true,
    }
}

/// True when `name` stands in `line` and is not a part of a longer word.
fn has_name(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        !line[..at].ends_with(is_word) && !line[at + name.len()..].starts_with(is_word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, mark: bool) -> String {
        let root = Path::new("/r");
        let mut graph = Graph::default();
        for (file, text) in [("a.md", text), ("b.md", "# Bee")] {
            let node = parse_node(root, &root.join(file), text);
            graph.nodes.insert(node.id.clone(), node);
        }
        let before = Before::of(&graph);
        graph.link();
        apply(
            &mut graph,
            &BTreeSet::from(["secret".into()]),
            &before,
            mark,
            "",
        );
        without_placeholders(&graph.nodes["a"].lines.join("\n"), true)
    }

    #[test]
    fn each_form_of_a_reference_loses_the_target() {
        for (text, want) in [
            ("See [it](secret.md).", "See it."),
            ("[it](./secret.md#x \"t\") [it](SECRET.MD)", "it it"),
            ("[it](secret.html) [it](secret)", "it it"),
            ("[[secret|label]] [[secret]]", "label another page"),
            ("![alt](secret.md)", "alt"),
            ("a ![](secret.md) b", "a  b"),
            ("<a href='secret.md'>x</a>", "x"),
            ("<A HREF=secret.md>x</A>", "x"),
            (
                "<div>\n<a\nhref=\"secret.md\">x</a>\n</div>",
                "<div>\n\nx\n</div>",
            ),
            ("<img src='secret.md'>", ""),
            ("<div>\n[it](secret.md)\n</div>", "<div>\n[it]\n</div>"),
            ("[it][r]\n\n[r]: secret.md\n[r]: secret.md", "it\n\n\n"),
            ("> See [a\n> link](secret.md) end", "> See a link\n>  end"),
            ("> <a\n> href='secret.md'>x</a> y", "> \n> x y"),
            ("[![i](b.png)](secret.md)", "![i](b.png)"),
        ] {
            assert_eq!(run(text, false), want, "{text}");
        }
    }

    #[test]
    fn other_links_and_code_stay() {
        let text = "[b](b.md) [[b]] [[gone]] [x](gone.md) `[s](secret.md)` `[[secret]]`\n\n```\n[[secret]] <a href='secret.md'>\n```";
        assert_eq!(run(text, true), text);
    }

    #[test]
    fn a_link_to_a_removed_section_loses_its_anchor_and_its_link() {
        let root = Path::new("/r");
        let mut graph = Graph::default();
        for (file, text) in [
            ("a.md", "[m](b.md#gone) [[b#gone|n]] [b](b.md#bee)"),
            ("b.md", "# Bee"),
        ] {
            let node = parse_node(root, &root.join(file), text);
            graph.nodes.insert(node.id.clone(), node);
        }
        let mut before = Before::of(&graph);
        before.anchors.insert(("b".into(), "gone".into()));
        graph.link();
        apply(&mut graph, &BTreeSet::new(), &before, false, "");
        assert_eq!(graph.nodes["a"].lines, ["m n [b](b.md#bee)"]);
    }

    #[test]
    fn the_mark_stands_behind_the_text() {
        assert_eq!(run("[it](secret.md)!", true), format!("it{MARK}!"));
        assert_eq!(
            run("[[secret]] [[secret|l]]", true),
            format!("{MARK} l{MARK}")
        );
    }

    #[test]
    fn a_title_with_only_a_removed_part_is_the_id() {
        let root = Path::new("/r");
        let mut graph = Graph::default();
        let node = parse_node(root, &root.join("a.md"), "# ![](secret.md)");
        graph.nodes.insert(node.id.clone(), node);
        let before = Before::of(&graph);
        graph.link();
        let gated = BTreeSet::from(["secret".into()]);
        apply(&mut graph, &gated, &before, false, "");
        assert_eq!(graph.nodes["a"].title, "a");
        assert_eq!(graph.nodes["a"].sections[0].slug, "section");
    }

    #[test]
    fn finds_a_full_name_and_the_parent_of_a_longer_one() {
        let names: BTreeSet<String> = [
            "A::B",
            "A::B::Deep",
            "A.B",
            "A::C::operator=",
            "A::C::operator==",
            "A::C::~C",
            "A::L<T>",
            "~D",
        ]
        .map(String::from)
        .into();
        let names = Names::new(&names);
        for (line, want) in [
            ("A::B", "A::B"),
            ("call A::B().", "A::B"),
            ("(::A::B): text", "A::B"),
            ("A::B::Nested and A::B::c", "A::B"),
            ("A::B::Deep", "A::B::Deep"),
            ("A::B::Deep, A::B", "A::B A::B::Deep"),
            ("See A.B.", "A.B"),
            ("A.B.c", "A.B"),
            ("xA::B A::Bc N::A::B n.A.B A::B2", ""),
            ("a == A::C::operator== b", "A::C::operator=="),
            ("A::C::operator=(x)", "A::C::operator="),
            ("A::C::~C() A::L<T>::size", "A::C::~C A::L<T>"),
            ("call ~D now", "~D"),
        ] {
            let found: Vec<&str> = names.in_line(line).into_iter().collect();
            assert_eq!(found.join(" "), want, "{line}");
        }
    }

    #[test]
    fn comments_go_but_not_marks_and_code() {
        let text = "a <!-- s --> b\n> <!--\n> s -->\n`<!-- c -->` \\<!-- t -->\n\n```\n<!-- c -->\n```\n<!--> d\n<!-- s";
        let want = "a  b\n> \n> \n`<!-- c -->` \\<!-- t -->\n\n```\n<!-- c -->\n```\n d\n";
        assert_eq!(without_comments(text, false), want);
        let page = "<!-- BEGIN HUMAN: A -->\n<!-- s\n```\n<!-- END HUMAN: A -->\n<!-- s -->\n<!-- END GENERATED: members -->";
        let kept =
            "<!-- BEGIN HUMAN: A -->\n\n\n<!-- END HUMAN: A -->\n\n<!-- END GENERATED: members -->";
        assert_eq!(without_comments(page, true), kept);
    }
}
