//! Graph model: markdown files are nodes, links are edges, headings are sections.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Section {
    pub heading: String,
    pub slug: String,
    pub level: usize,
    /// Line range in `Node::lines`: `start..end` (end exclusive).
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct LinkRef {
    /// Candidate id resolved relative to the linking file.
    pub rel_id: String,
    /// Target as written (used for a root-relative fallback).
    pub raw: String,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub title: String,
    pub when: String,
    pub tags: Vec<String>,
    /// Other frontmatter keys, for example `symbol`, `kind` and `audience` of a generated page.
    pub meta: BTreeMap<String, String>,
    pub links: Vec<LinkRef>,
    pub lines: Vec<String>,
    pub sections: Vec<Section>,
}

#[derive(Debug, Default)]
pub struct Graph {
    pub nodes: BTreeMap<String, Node>,
    pub out: BTreeMap<String, BTreeSet<String>>,
    pub back: BTreeMap<String, BTreeSet<String>>,
    /// (source id, target as written) for links that match no node.
    pub dangling: Vec<(String, String)>,
    pub root: PathBuf,
    /// Keeps API pages out of `map` and `search` (`[graph] api = false`, `--no-api`).
    pub hide_api: bool,
    /// Value of the key `symbol` to the id of its page.
    symbols: BTreeMap<String, String>,
}

impl Node {
    /// True for a page that `docatlas pages` wrote.
    pub fn is_api(&self) -> bool {
        self.meta.contains_key("symbol")
    }
}

impl Graph {
    pub fn load(root: &Path) -> Result<Graph, String> {
        if !root.is_dir() {
            return Err(format!("root is not a directory: {}", root.display()));
        }
        let mut files = Vec::new();
        scan(root, &mut files).map_err(|e| format!("scan failed: {e}"))?;
        files.sort();
        let mut g = Graph {
            root: root.canonicalize().unwrap_or(root.to_path_buf()),
            ..Graph::default()
        };
        for f in files {
            let text = fs::read_to_string(&f).map_err(|e| format!("read {}: {e}", f.display()))?;
            let node = parse_node(root, &f, &text);
            g.nodes.insert(node.id.clone(), node);
        }
        g.link();
        Ok(g)
    }

    /// True when `raw` names an existing file at the root or at any ancestor of it.
    fn exists_outside(&self, raw: &str) -> bool {
        self.root.ancestors().any(|a| a.join(raw).is_file())
    }

    /// The nodes that `map` and `search` show.
    pub fn listed(&self) -> impl Iterator<Item = &Node> {
        self.nodes
            .values()
            .filter(move |n| !(self.hide_api && n.is_api()))
    }

    /// The node that a link names: relative to its file, from the root, or by symbol name.
    pub fn resolve(&self, link: &LinkRef) -> Option<&str> {
        let raw = link.raw.trim_end_matches(".md");
        [link.rel_id.as_str(), raw]
            .into_iter()
            .find_map(|id| self.nodes.get_key_value(id).map(|(k, _)| k))
            .or_else(|| self.symbols.get(raw))
            .map(String::as_str)
    }

    /// Computes the edges. Call it again after a change of `nodes`.
    pub fn link(&mut self) {
        self.symbols.clear();
        for (id, node) in &self.nodes {
            if let Some(symbol) = node.meta.get("symbol") {
                // Two languages can share a name: the first id wins.
                self.symbols
                    .entry(symbol.clone())
                    .or_insert_with(|| id.clone());
            }
        }
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut back: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut dangling = Vec::new();
        for (id, node) in &self.nodes {
            for l in &node.links {
                match self.resolve(l) {
                    Some(t) if t != id => {
                        out.entry(id.clone()).or_default().insert(t.to_string());
                        back.entry(t.to_string()).or_default().insert(id.clone());
                    }
                    Some(_) => {}
                    None if self.exists_outside(&l.raw) => {}
                    None => dangling.push((id.clone(), l.raw.clone())),
                }
            }
        }
        self.out = out;
        self.back = back;
        self.dangling = dangling;
    }
}

fn scan(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        if path.is_dir() {
            scan(&path, out)?;
        } else if path.extension().map(|e| e == "md").unwrap_or(false) {
            out.push(path);
        }
    }
    Ok(())
}

fn id_from_path(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let s: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    s.join("/").trim_end_matches(".md").to_string()
}

fn list_value(v: &str) -> Vec<String> {
    v.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Resolve `target` relative to the directory of `from_id`, without touching the disk.
pub fn resolve_rel(from_id: &str, target: &str) -> String {
    let dir = Path::new(from_id).parent().unwrap_or(Path::new(""));
    let mut parts: Vec<String> = Vec::new();
    for c in dir.join(target).components() {
        match c {
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().to_string()),
            _ => {}
        }
    }
    parts.join("/").trim_end_matches(".md").to_string()
}

pub fn parse_node(root: &Path, path: &Path, text: &str) -> Node {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut id = id_from_path(root, path);
    let mut title = String::new();
    let mut when = String::new();
    let mut tags = Vec::new();
    let mut meta = BTreeMap::new();
    let mut fm_links: Vec<String> = Vec::new();

    let all: Vec<&str> = text.lines().collect();
    let mut body_start = 0;
    if all.first().map(|l| l.trim() == "---").unwrap_or(false) {
        if let Some(end) = all.iter().skip(1).position(|l| l.trim() == "---") {
            for l in &all[1..=end] {
                if let Some((k, v)) = l.split_once(':') {
                    match k.trim() {
                        "id" => id = v.trim().to_string(),
                        "title" => title = v.trim().trim_matches('"').to_string(),
                        "when" => when = v.trim().trim_matches('"').to_string(),
                        "tags" => tags = list_value(v),
                        "links" => fm_links = list_value(v),
                        key => {
                            let value = v.trim().trim_matches('"').to_string();
                            meta.insert(key.to_string(), value);
                        }
                    }
                }
            }
            body_start = end + 2;
        }
    }
    let lines: Vec<String> = all[body_start..].iter().map(|s| s.to_string()).collect();

    // Sections and links, ignoring fenced code.
    let mut heads: Vec<(usize, usize, String)> = Vec::new();
    let mut links: Vec<LinkRef> = fm_links
        .into_iter()
        .map(|t| LinkRef {
            rel_id: t.trim_end_matches(".md").to_string(),
            raw: t,
        })
        .collect();
    let is_api = meta.contains_key("symbol");
    let mut fence = Fence::default();
    for (i, line) in lines.iter().enumerate() {
        if fence.is_code(line) {
            continue;
        }
        let t = line.trim_start();
        let hashes = t.chars().take_while(|c| *c == '#').count();
        let is_heading = (1..=6).contains(&hashes) && t[hashes..].starts_with(' ');
        if is_heading {
            heads.push((i, hashes, t[hashes..].trim().to_string()));
        }
        if when.is_empty() {
            if let Some(rest) = t.strip_prefix("**Read this when:**") {
                when = rest.trim().to_string();
            }
        }
        // The machine writes these lines, and a type can contain `[[maybe_unused]]`.
        if is_api && (is_heading || t.starts_with("<!--")) {
            continue;
        }
        extract_links(&id, &blank_inline_code(line), &mut links);
    }
    if title.is_empty() {
        title = heads
            .iter()
            .find(|h| h.1 == 1)
            .map(|h| h.2.clone())
            .unwrap_or_else(|| id.clone());
    }

    let mut sections = Vec::new();
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for (k, (start, level, heading)) in heads.iter().enumerate() {
        let end = heads[k + 1..]
            .iter()
            .find(|h| h.1 <= *level)
            .map(|h| h.0)
            .unwrap_or(lines.len());
        let base = slugify(heading);
        let n = used.entry(base.clone()).or_insert(0);
        *n += 1;
        let slug = if *n == 1 { base } else { format!("{base}-{n}") };
        sections.push(Section {
            heading: heading.clone(),
            slug,
            level: *level,
            start: *start,
            end,
        });
    }

    Node {
        id,
        title,
        when,
        tags,
        meta,
        links,
        lines,
        sections,
    }
}

/// Follows fenced code. A fence closes with the same character, at least as often as it opened.
#[derive(Default)]
pub struct Fence {
    open: Option<(char, usize)>,
}

impl Fence {
    /// True between the first and the last line of a code block.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// True for a line of a code block, and for the fence lines themselves.
    pub fn is_code(&mut self, line: &str) -> bool {
        let t = line.trim();
        let mark = t.chars().next().filter(|c| matches!(c, '`' | '~'));
        let len = mark.map_or(0, |m| t.chars().take_while(|c| *c == m).count());
        match (self.open, mark) {
            (Some((c, n)), Some(m)) if c == m && len >= n && len == t.len() => {
                self.open = None;
                true
            }
            (Some(_), _) => true,
            // "```x```" on one line is inline code.
            (None, Some(m)) if len >= 3 && !(m == '`' && t[len..].contains('`')) => {
                self.open = Some((m, len));
                true
            }
            _ => false,
        }
    }
}

/// Replaces the inline code of a line with spaces, so that its text is not read as a link.
pub fn blank_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let len = rest[start..].bytes().take_while(|b| *b == b'`').count();
        let (before, after) = rest.split_at(start + len);
        out.push_str(before);
        // The code ends at the next run of exactly `len` marks.
        let mut from = 0;
        let mut end = None;
        while let Some(p) = after[from..].find('`') {
            let at = from + p;
            let run = after[at..].bytes().take_while(|b| *b == b'`').count();
            if run == len {
                end = Some(at);
                break;
            }
            from = at + run;
        }
        rest = match end {
            Some(at) => {
                out.push_str(&" ".repeat(at));
                out.push_str(&after[at..at + len]);
                &after[at + len..]
            }
            None => after,
        };
    }
    out.push_str(rest);
    out
}

fn extract_links(from_id: &str, line: &str, out: &mut Vec<LinkRef>) {
    // Markdown links: ](target)
    let mut rest = line;
    while let Some(p) = rest.find("](") {
        let after = &rest[p + 2..];
        if let Some(e) = after.find(')') {
            let target = after[..e].split('#').next().unwrap_or("").trim();
            if target.ends_with(".md") && !target.contains("://") {
                out.push(LinkRef {
                    rel_id: resolve_rel(from_id, target),
                    raw: target.to_string(),
                });
            }
            rest = &after[e..];
        } else {
            break;
        }
    }
    // Wikilinks: [[id]] or [[id|label]]
    let mut rest = line;
    while let Some(p) = rest.find("[[") {
        let after = &rest[p + 2..];
        if let Some(e) = after.find("]]") {
            let target = after[..e].split('|').next().unwrap_or("").trim();
            if !target.is_empty() {
                let t = target.trim_end_matches(".md").to_string();
                out.push(LinkRef {
                    rel_id: t.clone(),
                    raw: t,
                });
            }
            rest = &after[e + 2..];
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, text: &str) -> Node {
        parse_node(
            Path::new("/r"),
            &Path::new("/r").join(format!("{id}.md")),
            text,
        )
    }

    #[test]
    fn frontmatter_and_sections() {
        let n = node("a/b", "---\ntitle: T\nwhen: do x\ntags: [p, q]\n---\n# H\ntext\n## S1\none\n## S1\ntwo\n```\n# not a heading\n```\n");
        assert_eq!(n.title, "T");
        assert_eq!(n.when, "do x");
        assert_eq!(n.tags, vec!["p", "q"]);
        let slugs: Vec<_> = n.sections.iter().map(|s| s.slug.as_str()).collect();
        assert_eq!(slugs, vec!["h", "s1", "s1-2"]);
        assert_eq!(n.sections[0].end, n.lines.len());
    }

    #[test]
    fn keeps_other_frontmatter_keys() {
        let n = node(
            "x",
            "---\nsymbol: A::B\naudience: \"public\"\n---\n# A::B\n",
        );
        assert_eq!(n.meta["symbol"], "A::B");
        assert_eq!(n.meta["audience"], "public");
        assert_eq!(n.title, "A::B");
    }

    #[test]
    fn read_when_line_fallback() {
        let n = node("x", "# T\n\n**Read this when:** you build.\n");
        assert_eq!(n.when, "you build.");
    }

    #[test]
    fn strips_utf8_bom_before_frontmatter() {
        let n = node(
            "bom",
            "\u{feff}---\ntitle: BOM\nwhen: testing bom\n---\n# BOM\n",
        );
        assert_eq!(n.title, "BOM");
        assert_eq!(n.when, "testing bom");
    }

    #[test]
    fn a_fence_closes_only_with_an_equal_or_longer_fence() {
        let n = node(
            "x",
            "# T\n````text\n```\n# code [[a]]\n```\n````\n## S\n~~~\n```\n~~~\n```one``` [[b]]\n## E\n",
        );
        let slugs: Vec<_> = n.sections.iter().map(|s| s.slug.as_str()).collect();
        assert_eq!(slugs, ["t", "s", "e"]);
        let ids: Vec<_> = n.links.iter().map(|l| l.rel_id.as_str()).collect();
        assert_eq!(ids, ["b"]);
    }

    #[test]
    fn inline_code_holds_no_link() {
        assert_eq!(
            blank_inline_code("a `[[x]]` ``b`c`` é `d"),
            "a `     ` ``   `` é `d"
        );
        let n = node(
            "x",
            "`[[source]]` and `[a](b.md)` but [`c`](c.md), [[d|`e`]]",
        );
        let ids: Vec<_> = n.links.iter().map(|l| l.rel_id.as_str()).collect();
        assert_eq!(ids, ["c", "d"]);
    }

    #[test]
    fn an_api_page_has_no_link_in_machine_lines_and_is_found_by_symbol() {
        let api = "---\nsymbol: A::B\n---\n# A::B\n### A::B::F([[maybe_unused]] int)\n<!-- BEGIN HUMAN: A::B::F([[maybe_unused]] int) -->\nSee [[guide]].\n";
        let mut g = Graph::default();
        for n in [
            node("api/A.B", api),
            node("guide", "# G\n[[A::B]] [[A::C]]\n"),
        ] {
            g.nodes.insert(n.id.clone(), n);
        }
        g.link();
        assert!(g.out["guide"].contains("api/A.B"));
        assert!(g.out["api/A.B"].contains("guide"));
        assert_eq!(g.dangling, [("guide".to_string(), "A::C".to_string())]);
        assert_eq!(g.listed().count(), 2);
        g.hide_api = true;
        assert_eq!(g.listed().count(), 1);
    }

    #[test]
    fn links_resolve_relative() {
        let n = node(
            "a/b",
            "see [c](../c/d.md#sec) and [[e]] and [w](http://x/y.md)",
        );
        let ids: Vec<_> = n.links.iter().map(|l| l.rel_id.as_str()).collect();
        assert_eq!(ids, vec!["c/d", "e"]);
    }
}
