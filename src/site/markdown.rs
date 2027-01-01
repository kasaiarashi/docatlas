//! Markdown to HTML for the static site.

use crate::graph::{blank_inline_code, resolve_rel, Graph, LinkRef, Section};
use crate::site::highlight::highlight_html;
use crate::site::media::{code_path_text, file_link, FileLink};
use crate::site::paths::{asset_href, page_href};
use crate::site::redact::{self, html_tags};
use crate::site::template::escape_html;
use pulldown_cmark::{html, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::BTreeSet;
use std::ops::Range;

pub struct MdContext<'a> {
    pub graph: &'a Graph,
    /// The page whose text this is: its links start here.
    pub node_id: &'a str,
    /// The address that shows it: the page itself, or the start page or list of a folder.
    pub shell_id: &'a str,
    pub sections: &'a [Section],
    pub skip_first_h1: bool,
    pub gated: &'a BTreeSet<String>,
}

#[derive(Default)]
pub struct MdOutput {
    pub html: String,
    pub warnings: Vec<String>,
    /// The files that the HTML links, as paths below the graph root.
    pub files: BTreeSet<String>,
}

/// Stands in front of an address that is final, until all links of raw HTML are changed too.
const READY: &str = "docatlas-ready:";

pub fn render_body(ctx: &MdContext, body: &str) -> MdOutput {
    let title = ctx.graph.nodes.get(ctx.node_id).map(|n| n.title.as_str());
    let title = title.unwrap_or_default();
    let body = separate_callouts(body);
    let body = preprocess_wikilinks(ctx, &body);
    let skip_at = ctx
        .skip_first_h1
        .then(|| repeated_title(ctx.sections, title, &body))
        .flatten();
    let parser = Parser::new_ext(&body, options()).into_offset_iter();
    let mut state = RenderState {
        ctx,
        sec_idx: 0,
        skip_at,
        skipping_h1: false,
        seen_by_graph: false,
        anchored: false,
        in_code: false,
        code_lang: String::new(),
        code_buf: String::new(),
        dropped_links: Vec::new(),
        warnings: Vec::new(),
        files: BTreeSet::new(),
        image_depth: 0,
        quote_depth: 0,
        title: None,
    };
    let mut events: Vec<Event<'_>> = Vec::new();
    for (ev, range) in parser {
        state.event(&body, ev, range, &mut events);
    }
    let mut html_out = String::new();
    html::push_html(&mut html_out, events.into_iter());
    state.rewrite_raw_links(&mut html_out);
    let html_out = redact::clear(&html_out).replace(redact::MARK, redact::MARK_HTML);
    MdOutput {
        html: html_out,
        warnings: state.warnings,
        files: state.files,
    }
}

struct RenderState<'a> {
    ctx: &'a MdContext<'a>,
    sec_idx: usize,
    /// Position in the source of the heading that is not shown.
    skip_at: Option<usize>,
    skipping_h1: bool,
    /// True when the graph made a section for the heading that starts now.
    seen_by_graph: bool,
    /// True in a heading that has an anchor.
    anchored: bool,
    in_code: bool,
    code_lang: String,
    code_buf: String,
    /// For each open link: true when only its text stays.
    dropped_links: Vec<bool>,
    warnings: Vec<String>,
    files: BTreeSet<String>,
    /// Above 0 in the text of an image, which shows no links and no images.
    image_depth: usize,
    quote_depth: usize,
    /// Set while the first line of a callout is read.
    title: Option<Title>,
}

struct Title {
    /// Position in the source just behind the mark.
    mark_end: usize,
    default: String,
    empty: bool,
    /// Links and marked text that are not closed yet.
    open: usize,
}

impl<'a> RenderState<'a> {
    /// Turns a quote with a mark into a callout. All other events go to `map_event`.
    fn event<'b>(
        &mut self,
        body: &str,
        ev: Event<'b>,
        range: Range<usize>,
        out: &mut Vec<Event<'b>>,
    ) {
        if let Some(title) = &mut self.title {
            match ev {
                Event::Start(Tag::Paragraph) => {}
                // The mark itself.
                _ if range.end <= title.mark_end => {}
                Event::SoftBreak | Event::HardBreak if title.open == 0 => {
                    // A line without ">" goes on in the same paragraph.
                    self.close_title(out);
                    out.push(Event::Start(Tag::Paragraph));
                }
                Event::End(TagEnd::Paragraph) => self.close_title(out),
                mut ev => {
                    if title.empty {
                        if matches!(&ev, Event::InlineHtml(t) if redact::clear(t).is_empty()) {
                            return;
                        }
                        if let Event::Text(t) = &ev {
                            let t = redact::clear(t);
                            let t = t.trim_start();
                            if t.is_empty() {
                                return;
                            }
                            ev = Event::Text(t.to_string().into());
                        }
                    }
                    title.empty = false;
                    match &ev {
                        Event::Start(tag) if is_inline(&tag.to_end()) => title.open += 1,
                        Event::End(end) if is_inline(end) => title.open -= 1,
                        _ => {}
                    }
                    out.extend(self.map_event(ev));
                }
            }
            return;
        }
        if matches!(ev, Event::Start(Tag::Heading { .. })) {
            self.seen_by_graph = graph_sees(body, range.start);
            if self.skip_at == Some(range.start) {
                self.skip_at = None;
                self.skipping_h1 = true;
                // The count goes on behind the heading.
                let section = self.ctx.sections.get(self.sec_idx);
                if self.seen_by_graph && section.is_some_and(|s| s.level == 1) {
                    self.sec_idx += 1;
                }
                return;
            }
        }
        match ev {
            Event::Start(Tag::BlockQuote(_)) => {
                self.quote_depth += 1;
                let Some((kind, mark_end)) = callout_at(body, range.start) else {
                    out.push(ev);
                    return;
                };
                out.push(Event::Html(
                    format!(
                        "<blockquote class=\"da-callout da-callout-{kind}\">\n<p class=\"da-callout-title\">{}",
                        callout_icon(kind)
                    )
                    .into(),
                ));
                self.title = Some(Title {
                    mark_end,
                    default: kind.to_uppercase(),
                    empty: true,
                    open: 0,
                });
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.quote_depth -= 1;
                out.push(ev);
            }
            ev => out.extend(self.map_event(ev)),
        }
    }

    fn close_title(&mut self, out: &mut Vec<Event<'_>>) {
        if let Some(title) = self.title.take() {
            if title.empty {
                out.push(Event::Text(title.default.into()));
            }
            out.push(Event::Html("</p>\n".into()));
        }
    }

    fn map_event<'b>(&mut self, ev: Event<'b>) -> Vec<Event<'b>> {
        if self.in_code {
            return self.code_event(ev);
        }
        if self.skipping_h1 {
            if matches!(
                ev,
                Event::End(TagEnd::Heading(pulldown_cmark::HeadingLevel::H1))
            ) {
                self.skipping_h1 = false;
            }
            return vec![];
        }
        match ev {
            // A wide table scrolls in its own box, not the whole page.
            Event::Start(Tag::Table(_)) => vec![Event::Html(TABLE_WRAP.into()), ev],
            Event::End(TagEnd::Table) => vec![ev, Event::Html("</div>\n".into())],
            Event::Start(Tag::CodeBlock(kind)) => {
                self.in_code = true;
                self.code_buf.clear();
                self.code_lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                vec![]
            }
            Event::End(TagEnd::CodeBlock) => {
                self.in_code = false;
                let highlighted = highlight_html(&self.code_lang, &redact::clear(&self.code_buf));
                let lang_attr = if self.code_lang.is_empty() {
                    String::new()
                } else {
                    format!(" data-lang=\"{}\"", escape_html(&self.code_lang))
                };
                vec![Event::Html(
                    format!("<pre class=\"da-code\"{lang_attr}><code>{highlighted}</code></pre>\n")
                        .into(),
                )]
            }
            // The graph reads no headings in a quote, so they take no section and no anchor.
            Event::Start(Tag::Heading { .. }) | Event::End(TagEnd::Heading(_))
                if self.quote_depth > 0 =>
            {
                vec![ev]
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let l = level as usize;
                // A heading in a list or a setext heading is no section of the graph.
                if !self.seen_by_graph {
                    self.warnings.push(format!(
                        "heading without an anchor in {} (in a list, or underlined)",
                        self.ctx.node_id
                    ));
                } else if let Some(sec) = self.ctx.sections.get(self.sec_idx) {
                    if sec.level == l {
                        self.sec_idx += 1;
                        self.anchored = true;
                        return vec![Event::Html(
                            format!(
                                "<h{l}><a id=\"{}\" class=\"da-anchor\" href=\"#{}\"></a>",
                                escape_html(&sec.slug),
                                escape_html(&sec.slug)
                            )
                            .into(),
                        )];
                    }
                    self.warnings.push(format!(
                        "heading level mismatch in {} at section {}",
                        self.ctx.node_id, self.sec_idx
                    ));
                }
                vec![ev]
            }
            Event::End(TagEnd::Heading(level)) if self.anchored => {
                self.anchored = false;
                vec![Event::Html(format!("</h{}>\n", level as usize).into())]
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest = if link_type == LinkType::Email {
                    dest_url.to_string()
                } else {
                    match self.target(&dest_url) {
                        MdTarget::AsText => {
                            self.dropped_links.push(true);
                            return vec![Event::Html(code_path_text(&dest_url).into())];
                        }
                        MdTarget::Other => dest_url.to_string(),
                        MdTarget::Page(href) => href,
                        MdTarget::Missing(target) => {
                            // `docatlas check` fails on a dangling link. A gated page is no mistake.
                            if !self.ctx.gated.contains(&target) {
                                self.warnings.push(format!(
                                    "link to a page that is not in the site: {} -> {dest_url}",
                                    self.ctx.node_id
                                ));
                            }
                            self.dropped_links.push(true);
                            return vec![];
                        }
                    }
                };
                self.dropped_links.push(false);
                vec![Event::Start(Tag::Link {
                    link_type,
                    dest_url: format!("{READY}{dest}").into(),
                    title,
                    id,
                })]
            }
            Event::End(TagEnd::Link) if self.dropped_links.pop() == Some(true) => vec![],
            Event::Start(Tag::Image {
                dest_url,
                title,
                id,
                link_type,
            }) => {
                let target = if is_page(&dest_url) {
                    MdTarget::Other
                } else {
                    self.target(&dest_url)
                };
                let dest = match target {
                    MdTarget::AsText => {
                        return vec![Event::Html(code_path_text(&dest_url).into())];
                    }
                    MdTarget::Page(href) => href,
                    MdTarget::Other | MdTarget::Missing(_) => dest_url.to_string(),
                };
                self.image_depth += 1;
                vec![Event::Start(Tag::Image {
                    dest_url: format!("{READY}{dest}").into(),
                    title,
                    id,
                    link_type,
                })]
            }
            Event::End(TagEnd::Image) => {
                self.image_depth = self.image_depth.saturating_sub(1);
                vec![ev]
            }
            other => vec![other],
        }
    }

    /// Where a link leads. Keeps the files that the page needs, and the faults.
    fn target(&mut self, href: &str) -> MdTarget {
        let ctx = self.ctx;
        if is_page(href) {
            let (path, anchor) = match href.split_once('#') {
                Some((p, a)) => (p, Some(a)),
                None => (href, None),
            };
            let link = LinkRef {
                rel_id: resolve_rel(ctx.node_id, path),
                raw: path.to_string(),
            };
            return match ctx.graph.resolve(&link) {
                Some(id) => MdTarget::Page(page_href(ctx.shell_id, id, anchor)),
                None => MdTarget::Missing(link.rel_id),
            };
        }
        match file_link(&ctx.graph.root, ctx.node_id, href) {
            FileLink::Other => MdTarget::Other,
            FileLink::File { path, suffix } => {
                let href = asset_href(ctx.shell_id, &path) + &suffix;
                if self.image_depth == 0 {
                    self.files.insert(path);
                }
                MdTarget::Page(href)
            }
            FileLink::NotCopied { missing, as_text } => {
                if let Some(path) = missing.filter(|p| !names_page(ctx, p)) {
                    if self.image_depth == 0 {
                        self.warnings
                            .push(format!("link to a missing file: {} -> {path}", ctx.node_id));
                    }
                }
                if as_text {
                    MdTarget::AsText
                } else {
                    MdTarget::Other
                }
            }
        }
    }

    /// Changes the links of raw HTML. The links of markdown are ready at this point.
    fn rewrite_raw_links(&mut self, html: &mut String) {
        self.image_depth = 0;
        let mut result = String::with_capacity(html.len());
        let mut at = 0;
        for tag in html_tags(html) {
            for (name, value) in tag.attributes {
                let written = &html[value.clone()];
                if !matches!(name.as_str(), "href" | "src") || written.starts_with(READY) {
                    continue;
                }
                let href = redact::decode_references(written);
                let href = href.trim();
                if name == "src" && is_page(href) {
                    continue;
                }
                let new = match self.target(href) {
                    MdTarget::Other | MdTarget::AsText => continue,
                    MdTarget::Page(page) => escape_html(&page),
                    MdTarget::Missing(_) => "#".to_string(),
                };
                result.push_str(&html[at..value.start]);
                // A value without quotes can stay without them: the new one has no space.
                result.push_str(&new);
                at = value.end;
            }
        }
        result.push_str(&html[at..]);
        *html = result.replace(READY, "");
    }

    fn code_event<'b>(&mut self, ev: Event<'b>) -> Vec<Event<'b>> {
        match ev {
            Event::Text(t) => {
                self.code_buf.push_str(&t);
                vec![]
            }
            Event::End(TagEnd::CodeBlock) => {
                self.in_code = false;
                let highlighted = highlight_html(&self.code_lang, &redact::clear(&self.code_buf));
                let lang_attr = if self.code_lang.is_empty() {
                    String::new()
                } else {
                    format!(" data-lang=\"{}\"", escape_html(&self.code_lang))
                };
                vec![Event::Html(
                    format!("<pre class=\"da-code\"{lang_attr}><code>{highlighted}</code></pre>\n")
                        .into(),
                )]
            }
            Event::Code(_) => vec![],
            _ => vec![],
        }
    }
}

/// True when `graph.rs`, which reads lines, takes the heading at `at` as a section: nothing but
/// space stands before its `#`.
fn graph_sees(body: &str, at: usize) -> bool {
    let line = body[..at].rfind('\n').map_or(0, |p| p + 1);
    body[line..at].trim().is_empty() && body[at..].trim_start().starts_with('#')
}

/// The position of the `#` heading that the page already shows as its title. It is the heading
/// that gave the title, or else one that nothing shown stands before. A heading in a quote or a
/// list is never taken.
fn repeated_title(sections: &[Section], title: &str, body: &str) -> Option<usize> {
    let name = |text: &str| {
        let text = redact::clear(text).replace(redact::MARK, "");
        text.trim().to_string()
    };
    let title = name(title);
    let giving = sections.iter().find(|s| s.level == 1);
    let mut before = Vec::new();
    let mut nesting = 0usize;
    let mut opening = None;
    // It stays true: what stands before one heading also stands before each later one.
    let mut shown_before = false;
    let mut seen_h1 = false;
    let mut events = Parser::new_ext(body, options()).into_offset_iter();
    while let Some((ev, range)) = events.next() {
        match &ev {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) => nesting += 1,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_)) => nesting -= 1,
            Event::Start(Tag::Heading { level, .. }) if *level as usize == 1 => {
                let first_of_graph = !seen_h1 && graph_sees(body, range.start);
                seen_h1 |= first_of_graph;
                if nesting == 0 {
                    if !shown_before {
                        let mut shown = String::new();
                        html::push_html(&mut shown, before.iter().cloned());
                        shown_before = shows(&redact::clear(&shown));
                        if !shown_before {
                            opening = Some(range.start);
                        }
                    }
                    if first_of_graph {
                        let text: String = events
                            .by_ref()
                            .map(|(ev, _)| ev)
                            .take_while(|ev| !matches!(ev, Event::End(TagEnd::Heading(_))))
                            .filter_map(|ev| match ev {
                                Event::Text(t) | Event::Code(t) => Some(t.to_string()),
                                _ => None,
                            })
                            .collect();
                        let same = name(&text) == title
                            || giving.is_some_and(|s| name(&s.heading) == title);
                        return if same { Some(range.start) } else { opening };
                    }
                }
                if seen_h1 {
                    return opening;
                }
            }
            _ => {}
        }
        before.push(ev);
    }
    opening
}

/// True when a reader sees something of `html`: text, or an element that shows without text.
fn shows(html: &str) -> bool {
    let mut rest = html.to_string();
    while let Some(start) = rest.find("<!--") {
        let end = rest[start..]
            .find("-->")
            .map_or(rest.len(), |p| start + p + 3);
        rest.replace_range(start..end, "");
    }
    let mut at = 0;
    for tag in html_tags(&rest) {
        let media = matches!(
            tag.name.as_str(),
            "img" | "hr" | "video" | "audio" | "iframe" | "svg" | "input" | "table" | "object"
        );
        if media || !rest[at..tag.range.start].trim().is_empty() {
            return true;
        }
        at = tag.range.end;
    }
    !rest[at..].trim().is_empty()
}

/// The keyboard can reach the box and scroll it.
const TABLE_WRAP: &str =
    "<div class=\"da-table-wrap\" role=\"region\" aria-label=\"Table\" tabindex=\"0\">\n";

pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
}

/// The lines of `body`, each with its position.
fn lines_of(body: &str) -> impl Iterator<Item = (usize, &str)> {
    body.split_inclusive('\n').scan(0, |at, line| {
        let start = *at;
        *at += line.len();
        Some((start, line))
    })
}

fn code_blocks(body: &str) -> Vec<Range<usize>> {
    Parser::new_ext(body, options())
        .into_offset_iter()
        .filter(|(ev, _)| matches!(ev, Event::Start(Tag::CodeBlock(_))))
        .map(|(_, range)| range)
        .collect()
}

/// True when the line is a part of a code block, also of one in a quote.
fn in_code_block(blocks: &[Range<usize>], start: usize, line: &str) -> bool {
    let end = start + line.trim_end().len();
    blocks.iter().any(|b| b.start < end && start < b.end)
}

/// Cuts at most `max` quote marks. Returns their number and the text behind them.
fn unquote(line: &str, max: usize) -> (usize, &str) {
    let mut depth = 0;
    let mut rest = line;
    while depth < max {
        let Some(next) = rest.trim_start().strip_prefix('>') else {
            break;
        };
        rest = next.strip_prefix(' ').unwrap_or(next);
        depth += 1;
    }
    (depth, rest)
}

/// Puts an empty line before and behind the line of a mark where the quote goes on. Then each
/// callout is a quote of its own, also without an empty line between two of them.
fn separate_callouts(body: &str) -> String {
    let code = code_blocks(body);
    let inline = inline_elements(body);
    let lines: Vec<(usize, &str)> = lines_of(body).collect();
    let mut out = String::with_capacity(body.len());
    for (i, (start, line)) in lines.iter().enumerate() {
        let (depth, rest) = unquote(line, usize::MAX);
        let marked = depth > 0
            && parse_callout_marker(rest).is_some()
            && !in_code_block(&code, *start, line);
        if !marked {
            out.push_str(line);
            continue;
        }
        // The marks of this line, up to the last ">".
        let quote = line[..line.len() - rest.len()].trim_end();
        let depth_at = |j: usize| lines.get(j).map_or(0, |(_, l)| unquote(l, usize::MAX).0);
        if i > 0 && depth_at(i - 1) > 0 {
            out.push_str(&quote[..quote.len() - 1]);
            out.push('\n');
        }
        out.push_str(line);
        // An element that goes over the end of the line must stay in one paragraph.
        let end = start + line.trim_end().len();
        let open = inline.iter().any(|e| e.start < end && end < e.end);
        if depth_at(i + 1) >= depth && !open {
            out.push_str(quote);
            out.push('\n');
        }
    }
    out
}

/// The ranges of the links, images and marked text.
fn inline_elements(body: &str) -> Vec<Range<usize>> {
    Parser::new_ext(body, options())
        .into_offset_iter()
        .filter(|(ev, _)| matches!(ev, Event::Start(tag) if is_inline(&tag.to_end())))
        .map(|(_, range)| range)
        .collect()
}

fn is_inline(end: &TagEnd) -> bool {
    matches!(
        end,
        TagEnd::Link | TagEnd::Image | TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough
    )
}

/// Decoration: the title names the kind. The element takes its colour from the title.
fn callout_icon(kind: &str) -> String {
    let shape = match kind {
        "tip" => "<path d=\"M9 18h6M10 22h4M8.5 14.5a6 6 0 1 1 7 0c-.6.5-1 1.2-1 2v1.5h-5V16.5c0-.8-.4-1.5-1-2z\"/>",
        "important" => "<path d=\"M4 4h16v12h-8l-5 4v-4H4zM12 7v3M12 13v.01\"/>",
        "warning" => "<path d=\"M12 3 2 20h20zM12 10v4M12 17v.01\"/>",
        "caution" => "<path d=\"M8 2h8l6 6v8l-6 6H8l-6-6V8zM12 7v6M12 16.5v.01\"/>",
        _ => "<circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"M12 11v6M12 7v.01\"/>",
    };
    format!(
        "<svg class=\"da-callout-icon\" viewBox=\"0 0 24 24\" aria-hidden=\"true\">{shape}</svg>"
    )
}

/// The kind of the callout whose quote starts at `at`, and the position behind its mark.
fn callout_at(body: &str, at: usize) -> Option<(&'static str, usize)> {
    let line = body[at..].lines().next()?;
    let rest = line.trim_start().strip_prefix('>')?.trim_start();
    let (kind, title) = parse_callout_marker(rest)?;
    let mark = rest.trim_end().len() - title.len();
    let mark_end = at + (line.len() - rest.len()) + rest[..mark].trim_end().len();
    Some((kind, mark_end))
}

/// The markdown as a reader sees it: without the targets of links, and without the quote and
/// callout marks. For the search index and for short descriptions.
pub fn readable(markdown: &str) -> String {
    let code = code_blocks(markdown);
    let mut parser = Parser::new_ext(markdown, options()).into_offset_iter();
    let mut cuts: Vec<Range<usize>> = parser
        .reference_definitions()
        .iter()
        .map(|(_, def)| def.span.clone())
        .collect();
    let mut quotes = Vec::new();
    // Open links: the range of the link and of the text in it.
    let mut links: Vec<(Range<usize>, Option<Range<usize>>)> = Vec::new();
    for (ev, range) in parser.by_ref() {
        if matches!(ev, Event::End(TagEnd::Link | TagEnd::Image)) {
            if let Some((link, text)) = links.pop() {
                let text = text.unwrap_or(link.end..link.end);
                cuts.push(link.start..text.start);
                cuts.push(text.end..link.end);
            }
            continue;
        }
        if let Some((_, text)) = links.last_mut() {
            let start = text
                .as_ref()
                .map_or(range.start, |t| t.start.min(range.start));
            let end = text.as_ref().map_or(range.end, |t| t.end.max(range.end));
            *text = Some(start..end);
        }
        match ev {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => links.push((range, None)),
            Event::Start(Tag::BlockQuote(_)) => quotes.push(range),
            // A tag of raw HTML with an address can name a page too.
            Event::Html(_) | Event::InlineHtml(_) => {
                for tag in html_tags(&markdown[range.clone()]) {
                    let address = tag
                        .attributes
                        .iter()
                        .any(|(name, _)| name == "href" || name == "src");
                    if address || tag.name == "/a" {
                        cuts.push(range.start + tag.range.start..range.start + tag.range.end);
                    }
                }
            }
            _ => {}
        }
    }
    for (start, line) in lines_of(markdown) {
        let end = start + line.trim_end().len();
        let max = quotes
            .iter()
            .filter(|q| q.start < end && start < q.end)
            .count();
        let (depth, rest) = unquote(line, max);
        let at = start + (line.len() - rest.len());
        cuts.push(start..at);
        if !in_code_block(&code, start, line) {
            let mark = rest.trim_start();
            if depth > 0 && parse_callout_marker(mark).is_some() {
                let from = at + (rest.len() - mark.len());
                cuts.push(from..from + mark.find(']').map_or(0, |p| p + 1));
            }
            // "[[id|label]]" becomes its label and "[[id]]" its id.
            for (open, close) in wikilinks(rest) {
                let inner = &rest[open + 2..close];
                let label = inner.find('|').map_or(0, |p| p + 1);
                cuts.push(at + open..at + open + 2 + label);
                cuts.push(at + close..at + close + 2);
            }
        }
    }

    cuts.sort_by_key(|c| c.start);
    let mut text = String::with_capacity(markdown.len());
    let mut at = 0;
    for cut in cuts {
        if cut.start > at {
            text.push_str(&markdown[at..cut.start]);
        }
        at = at.max(cut.end);
    }
    text.push_str(&markdown[at..]);
    text
}

fn parse_callout_marker(rest: &str) -> Option<(&'static str, &str)> {
    let rest = rest.trim();
    if !rest.starts_with("[!") {
        return None;
    }
    let end = rest.find(']')?;
    // "[!NOTE](page.md)" is a link and no mark.
    if rest[end + 1..].starts_with(|c: char| !c.is_whitespace()) {
        return None;
    }
    let kind = match &rest[2..end] {
        "NOTE" => "note",
        "TIP" => "tip",
        "IMPORTANT" => "important",
        "WARNING" => "warning",
        "CAUTION" => "caution",
        _ => return None,
    };
    let title = rest[end + 1..].trim();
    Some((kind, title))
}

fn preprocess_wikilinks(ctx: &MdContext, body: &str) -> String {
    let code = code_blocks(body);
    let mut out = String::with_capacity(body.len());
    for (start, line) in lines_of(body) {
        if !line.contains("[[") || in_code_block(&code, start, line) {
            out.push_str(line);
            continue;
        }
        let mut at = 0;
        for (open, close) in wikilinks(line) {
            out.push_str(&line[at..open]);
            out.push_str(&wikilink(ctx, &line[open + 2..close]));
            at = close + 2;
        }
        out.push_str(&line[at..]);
    }
    out
}

/// The positions of `[[` and `]]` of each wiki link of a line that is not in inline code.
fn wikilinks(line: &str) -> Vec<(usize, usize)> {
    // `text` has the same length as `line`, and its code is blank.
    let text = blank_inline_code(line);
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find("[[").map(|p| at + p) {
        let Some(close) = text[open..].find("]]").map(|p| open + p) else {
            break;
        };
        found.push((open, close));
        at = close + 2;
    }
    found
}

fn wikilink(ctx: &MdContext, inner: &str) -> String {
    let (target, label) = match inner.split_once('|') {
        Some((t, l)) => (t.trim(), Some(l.trim())),
        None => (inner.trim(), None),
    };
    let id = target.trim_end_matches(".md");
    let link = LinkRef {
        rel_id: id.to_string(),
        raw: id.to_string(),
    };
    match ctx.graph.resolve(&link) {
        Some(id) => format!(
            "<a href=\"{READY}{}\">{}</a>",
            escape_html(&page_href(ctx.shell_id, id, None)),
            escape_html(label.unwrap_or(&ctx.graph.nodes[id].title))
        ),
        None => escape_html(label.unwrap_or(target)),
    }
}

enum MdTarget {
    /// The link stays as written.
    Other,
    /// The address of a page or of a copied file.
    Page(String),
    /// A page that is not in the site, with the id that the link would have.
    Missing(String),
    /// Only the text and the path stay.
    AsText,
}

/// True when `href` names a markdown file.
fn is_page(href: &str) -> bool {
    !href.contains("://") && href.split('#').next().is_some_and(|p| p.ends_with(".md"))
}

/// True when the author wrote the address of a page as the site has it, or when the build leaves
/// that page out: no output names it, also no warning.
fn names_page(ctx: &MdContext, path: &str) -> bool {
    let rel = resolve_rel(ctx.node_id, path);
    let id = rel.strip_suffix(".html").unwrap_or(&rel);
    if ctx.gated.contains(id) {
        return true;
    }
    let folder = id.strip_suffix("index").unwrap_or("-");
    rel != id
        && (ctx
            .graph
            .nodes
            .keys()
            .any(|n| n == id || n.starts_with(folder))
            || id.starts_with("_docatlas/")
            || id.contains("_module/"))
}

pub fn node_body_lines(node: &crate::graph::Node) -> String {
    node.lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::parse_node;
    use std::path::Path;

    fn render(body: &str) -> MdOutput {
        let root = Path::new("/r");
        let mut graph = Graph::default();
        graph.root = root.into();
        for (file, text) in [("a.md", "# A"), ("sub/b.md", "# Bee")] {
            let node = parse_node(root, &root.join(file), text);
            graph.nodes.insert(node.id.clone(), node);
        }
        graph.link();
        let gated = BTreeSet::from(["secret".to_string()]);
        let ctx = MdContext {
            graph: &graph,
            node_id: "a",
            shell_id: "a",
            sections: &[],
            skip_first_h1: false,
            gated: &gated,
        };
        render_body(&ctx, body)
    }

    fn note() -> String {
        format!(
            "<blockquote class=\"da-callout da-callout-note\">\n<p class=\"da-callout-title\">{}",
            callout_icon("note")
        )
    }

    #[test]
    fn each_kind_of_callout_has_its_own_icon_and_colour() {
        let css = include_str!("../../assets/style.css");
        let mut lines = css.lines();
        let themes = [lines.next().unwrap(), lines.next().unwrap()];
        let mut icons = BTreeSet::new();
        let mut colours = [BTreeSet::new(), BTreeSet::new()];
        for kind in ["note", "tip", "important", "warning", "caution"] {
            let html = render(&format!("> [!{}]\n> text\n", kind.to_uppercase())).html;
            let icon = html.split("<svg").nth(1).unwrap().split("</svg>").next();
            icons.insert(icon.unwrap().to_string());
            let token = format!("--callout-{kind}:");
            for (theme, found) in themes.iter().zip(&mut colours) {
                let value = theme
                    .split(&token)
                    .nth(1)
                    .unwrap_or_else(|| panic!("no {token}"));
                found.insert(value.split([';', '}']).next().unwrap());
            }
            assert!(css.contains(&format!("var(--callout-{kind})")), "{kind}");
        }
        assert_eq!(icons.len(), 5);
        assert!(colours.iter().all(|c| c.len() == 5), "{colours:?}");
    }

    #[test]
    fn a_callout_renders_its_markdown() {
        let out = render("> [!NOTE]\n> See [bee](sub/b.md), [[sub/b]] and **bold** `code`.\n>\n> - one\n> - two\n\nAfter.\n");
        let want = note() + "NOTE</p>\n<p>See <a href=\"sub/b.html\">bee</a>, <a href=\"sub/b.html\">Bee</a> and <strong>bold</strong> <code>code</code>.</p>\n<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n</blockquote>\n<p>After.</p>\n";
        assert_eq!(out.html, want);
        assert!(out.warnings.is_empty());
        let two = render("> [!NOTE]\n> first\n>\n> second\n").html;
        assert!(two.contains("<p>first</p>\n<p>second</p>"), "{two}");
    }

    #[test]
    fn text_behind_the_mark_is_the_title() {
        let out = render("> [!NOTE] Read [bee](sub/b.md) **now**\n> body\n").html;
        let want = note() + "Read <a href=\"sub/b.html\">bee</a> <strong>now</strong></p>\n<p>body</p>\n</blockquote>\n";
        assert_eq!(out, want);
        // A line without ">" belongs to the callout.
        let lazy = render("> [!NOTE]\nbody\n").html;
        assert_eq!(lazy, note() + "NOTE</p>\n<p>body</p>\n</blockquote>\n");
    }

    #[test]
    fn callouts_in_a_row_and_nested_stay_apart() {
        for gap in ["", ">\n", "\n"] {
            let html = render(&format!("> [!NOTE]\n> - a\n{gap}> [!TIP]\n> b\n")).html;
            assert_eq!(html.matches("<blockquote").count(), 2, "{html}");
            assert_eq!(html.matches("</blockquote>").count(), 2, "{html}");
            assert!(
                html.find("</blockquote>") < html.find("da-callout-tip"),
                "{html}"
            );
            assert!(!html.contains("[!"), "{html}");
        }
        let html = render("> [!NOTE]\n> a\n> > [!TIP]\n> > b\n").html;
        assert!(
            html.find("da-callout-tip") < html.find("</blockquote>"),
            "{html}"
        );
        assert!(html.contains("<p>b</p>"), "{html}");
    }

    #[test]
    fn marks_in_code_and_quotes_without_mark_stay() {
        let html = render("```\n> [!NOTE]\n> [[sub/b]]\n```\n").html;
        assert!(
            !html.contains("da-callout") && html.contains("[[sub/b]]"),
            "{html}"
        );
        let html = render("> ```\n> [!NOTE]\n> [[sub/b]]\n> ```\n").html;
        assert!(
            !html.contains("da-callout") && !html.contains("<a "),
            "{html}"
        );
        assert_eq!(
            render("> plain\n").html,
            "<blockquote>\n<p>plain</p>\n</blockquote>\n"
        );
        let link = render("> [!NOTE](sub/b.md)\n").html;
        assert!(!link.contains("da-callout"), "{link}");
    }

    #[test]
    fn links_in_a_callout_follow_the_link_rules() {
        let out =
            render("> [!NOTE] [zebra](secret.md)\n> [zebra](secret.md) and [gone](gone.md)\n");
        assert!(
            !out.html.contains("secret") && !out.html.contains("<a "),
            "{}",
            out.html
        );
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("gone.md"));
    }

    #[test]
    fn a_markdown_table_scrolls_in_its_own_box() {
        let table = "| a | b |\n|---|---|\n| one | `two` |\n";
        let html = render(table).html;
        assert!(html.starts_with(&format!("{TABLE_WRAP}<table>")), "{html}");
        assert!(html.ends_with("</table>\n</div>\n"), "{html}");
        let quoted: String = table.lines().map(|l| format!("> {l}\n")).collect();
        let html = render(&format!("> [!NOTE]\n{quoted}")).html;
        assert!(
            html.contains(&format!("</p>\n{TABLE_WRAP}<table>")),
            "{html}"
        );
        assert!(
            html.ends_with("</table>\n</div>\n</blockquote>\n"),
            "{html}"
        );
        // A table of raw HTML stays as the author wrote it.
        let raw = "<table><tr><td>x</td></tr></table>\n";
        assert_eq!(render(raw).html, raw);
    }

    #[test]
    fn a_title_goes_on_until_its_element_is_closed() {
        let link = render("> [!NOTE] See [a\n> link](sub/b.md) end\n> body\n").html;
        let want = format!(
            "{}See <a href=\"sub/b.html\">a\nlink</a> end</p>\n<p>body</p>\n</blockquote>\n",
            note()
        );
        assert_eq!(link, want);
        let bold = render("> [!NOTE] See **a\n> b** end\n").html;
        let want = note() + "See <strong>a\nb</strong> end</p>\n</blockquote>\n";
        assert_eq!(bold, want);
    }

    #[test]
    fn raw_links_in_each_form_point_at_the_built_page() {
        let html = render("<a href='sub/b.md'>1</a> <A HREF=sub/b.md>2</A>\n").html;
        assert_eq!(html.matches("sub/b.html").count(), 2, "{html}");
    }

    #[test]
    fn first_h1_drops_all_events_including_code_and_links() {
        let root = Path::new("/r");
        let body = "# Install `atlas_net` via [bee](sub/b.md), [[sub/b]] and **bold**\n\nBody paragraph.\n\n## Details\n\nMore text.\n\n# Second heading\n\nAfter.\n";
        let mut graph = Graph::default();
        graph.root = root.into();
        let node = parse_node(root, &root.join("a.md"), body);
        let sections = node.sections.clone();
        graph.nodes.insert(node.id.clone(), node);
        let b = parse_node(root, &root.join("sub/b.md"), "# Bee\n");
        graph.nodes.insert(b.id.clone(), b);
        graph.link();
        let gated = BTreeSet::new();
        let ctx = MdContext {
            graph: &graph,
            node_id: "a",
            shell_id: "a",
            sections: &sections,
            skip_first_h1: true,
            gated: &gated,
        };
        let out = render_body(&ctx, body);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert!(
            out.html.starts_with("<p>Body paragraph.</p>\n"),
            "{}",
            out.html
        );
        for omitted in [
            "Install",
            "atlas_net",
            "bee",
            "Bee",
            "sub/b.html",
            "bold",
            "<code>",
            "<a href=\"sub/b.html\">",
        ] {
            assert!(!out.html.contains(omitted), "{omitted} in {}", out.html);
        }
        assert!(
            out.html.contains(
                "<h2><a id=\"details\" class=\"da-anchor\" href=\"#details\"></a>Details</h2>\n"
            ),
            "{}",
            out.html
        );
        assert!(
            out.html.contains(
                "<h1><a id=\"second-heading\" class=\"da-anchor\" href=\"#second-heading\"></a>Second heading</h1>\n"
            ),
            "{}",
            out.html
        );
        // A missing link inside the skipped H1 leaves no text and no unbalanced link state.
        let missing = "# Title with [gone](gone.md) and `x`\n\nSee [bee](sub/b.md).\n";
        let missing_node = parse_node(root, &root.join("a.md"), missing);
        let ctx_missing = MdContext {
            graph: &graph,
            node_id: "a",
            shell_id: "a",
            sections: &missing_node.sections,
            skip_first_h1: true,
            gated: &gated,
        };
        let out_missing = render_body(&ctx_missing, missing);
        assert_eq!(
            out_missing.html,
            "<p>See <a href=\"sub/b.html\">bee</a>.</p>\n"
        );
        assert!(
            out_missing.warnings.is_empty(),
            "{:?}",
            out_missing.warnings
        );
    }

    #[test]
    fn readable_text_has_no_marks_and_no_targets() {
        let text = readable("> [!NOTE] Title\n> A [two\n> lines](secret.md), [ref][r], [[secret|label]], ![img](secret.png) <a href=\"secret.md\">tag</a> `[x](y.md)`\n> > deep\n\nOut [side](out.md).\n\n[r]: secret.md\n\n```\n> prompt\n```\n");
        assert!(!text.contains("secret") && !text.contains("[!"), "{text}");
        assert!(!text.contains("out.md"), "{text}");
        for kept in [
            "Title",
            "two\nlines",
            "ref",
            "label",
            "img",
            "tag",
            "side",
            "`[x](y.md)`",
            "\ndeep",
            "> prompt",
        ] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
    }
}
