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

    fn link(&mut self) {
        let ids: BTreeSet<String> = self.nodes.keys().cloned().collect();
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut back: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut dangling = Vec::new();
        for (id, node) in &self.nodes {
            for l in &node.links {
                let raw_id = l.raw.trim_end_matches(".md").to_string();
                let target = if ids.contains(&l.rel_id) {
                    Some(l.rel_id.clone())
                } else if ids.contains(&raw_id) {
                    Some(raw_id)
                } else {
                    None
                };
                match target {
                    Some(t) if &t != id => {
                        out.entry(id.clone()).or_default().insert(t.clone());
                        back.entry(t).or_default().insert(id.clone());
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
fn resolve_rel(from_id: &str, target: &str) -> String {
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
                        _ => {}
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
    let mut fence = false;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            heads.push((i, hashes, t[hashes..].trim().to_string()));
        }
        if when.is_empty() {
            if let Some(rest) = t.strip_prefix("**Read this when:**") {
                when = rest.trim().to_string();
            }
        }
        extract_links(&id, line, &mut links);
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
        links,
        lines,
        sections,
    }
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
    fn links_resolve_relative() {
        let n = node(
            "a/b",
            "see [c](../c/d.md#sec) and [[e]] and [w](http://x/y.md)",
        );
        let ids: Vec<_> = n.links.iter().map(|l| l.rel_id.as_str()).collect();
        assert_eq!(ids, vec!["c/d", "e"]);
    }
}
