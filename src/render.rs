//! Text output shared by the CLI and the MCP server.

use crate::config::Audience;
use crate::graph::Graph;
use crate::search::search;

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(n).collect::<String>())
    }
}

/// One line per node: the cheapest view of the whole graph.
pub fn map(g: &Graph) -> String {
    let mut o = String::new();
    for n in g.listed() {
        o.push_str(&format!(
            "{} | {} | {}\n",
            n.id,
            n.title,
            clip(&n.when, 140)
        ));
    }
    o
}

pub fn search_text(g: &Graph, query: &str, limit: usize) -> String {
    let hits = search(g, query, limit);
    if hits.is_empty() {
        return format!("No match for \"{query}\". Run `map` to list every node.\n");
    }
    let mut o = String::new();
    for (i, h) in hits.iter().enumerate() {
        let n = &g.nodes[&h.id];
        o.push_str(&format!(
            "{}. {}  ({:.1})  {}\n",
            i + 1,
            n.id,
            h.score,
            n.title
        ));
        if !n.when.is_empty() {
            o.push_str(&format!("   when: {}\n", clip(&n.when, 160)));
        }
        for (slug, heading) in &h.sections {
            o.push_str(&format!("   > {}#{}  ({})\n", n.id, slug, heading));
        }
    }
    o
}

/// `id` gives the outline. `id#section` gives that section. `full` gives the whole body.
pub fn get(g: &Graph, target: &str, full: bool) -> Result<String, String> {
    let (id, sec) = match target.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (target, None),
    };
    let id = id.trim_end_matches(".md");
    let key = g
        .nodes
        .keys()
        .find(|k| k.eq_ignore_ascii_case(id))
        .cloned()
        .unwrap_or_else(|| id.to_string());
    let id = key.as_str();
    let n = g.nodes.get(id).ok_or_else(|| {
        let near: Vec<&str> = g
            .nodes
            .keys()
            .filter(|k| k.contains(id))
            .map(|k| k.as_str())
            .take(5)
            .collect();
        format!(
            "unknown node \"{id}\". Similar: [{}]. Use `map`.",
            near.join(", ")
        )
    })?;
    if let Some(sec) = sec {
        let s = n
            .sections
            .iter()
            .find(|s| s.slug == sec)
            .or_else(|| n.sections.iter().find(|s| s.slug.contains(sec)))
            .ok_or_else(|| {
                let all: Vec<&str> = n.sections.iter().map(|s| s.slug.as_str()).collect();
                format!(
                    "unknown section \"{sec}\" in {id}. Sections: [{}]",
                    all.join(", ")
                )
            })?;
        return Ok(format!(
            "[{}#{}]\n{}\n",
            n.id,
            s.slug,
            n.lines[s.start..s.end].join("\n")
        ));
    }
    if full {
        return Ok(format!("[{}]\n{}\n", n.id, n.lines.join("\n")));
    }
    let mut o = format!("{} - {}\n", n.id, n.title);
    if !n.when.is_empty() {
        o.push_str(&format!("when: {}\n", n.when));
    }
    if !n.tags.is_empty() {
        o.push_str(&format!("tags: {}\n", n.tags.join(", ")));
    }
    o.push_str(&format!("size: {} lines\noutline:\n", n.lines.len()));
    for s in &n.sections {
        o.push_str(&format!(
            "{}- {}#{}  (lines {}-{}, {})\n",
            "  ".repeat(s.level.saturating_sub(1)),
            n.id,
            s.slug,
            s.start + 1,
            s.end,
            s.heading
        ));
    }
    let join = |s: Option<&std::collections::BTreeSet<String>>| {
        s.map(|s| s.iter().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    o.push_str(&format!(
        "links to: {}\nlinked from: {}\n",
        join(g.out.get(id)),
        join(g.back.get(id))
    ));
    o.push_str("fetch: get <id>#<section>, or get <id> --full\n");
    Ok(o)
}

pub fn links(g: &Graph, id: &str) -> Result<String, String> {
    if !g.nodes.contains_key(id) {
        return Err(format!("unknown node \"{id}\""));
    }
    let mut o = String::new();
    for (label, set) in [("links to", g.out.get(id)), ("linked from", g.back.get(id))] {
        o.push_str(&format!("{label}:\n"));
        for t in set.into_iter().flatten() {
            o.push_str(&format!("  {} | {}\n", t, g.nodes[t].title));
        }
    }
    Ok(o)
}

/// Returns (report, ok). Dangling links fail the check. A missing `when` is a warning.
/// Links that a site of `level` would lose: from a page that it has to one that it leaves out.
pub fn check_audience(
    g: &Graph,
    audience: &Audience,
    level: &str,
) -> Result<(String, bool), String> {
    let rank = |name: &str| audience.levels.iter().position(|l| l == name);
    let site = rank(level).ok_or_else(|| {
        format!(
            "unknown audience level: {level} (levels: {})",
            audience.levels.join(", ")
        )
    })?;
    let mut levels = std::collections::BTreeMap::new();
    for (id, node) in &g.nodes {
        let name = node
            .meta
            .get("audience")
            .map_or_else(|| audience.page_level(), String::as_str);
        let rank = rank(name)
            .ok_or_else(|| format!("{id}: audience \"{name}\" is not in [audience] levels"))?;
        levels.insert(id.as_str(), (rank, name));
    }
    let mut o = String::new();
    let mut count = 0;
    for (from, targets) in &g.out {
        let Some(&(from_rank, from_name)) = levels.get(from.as_str()) else {
            continue;
        };
        if from_rank > site {
            continue;
        }
        for to in targets {
            let Some(&(to_rank, to_name)) = levels.get(to.as_str()) else {
                continue;
            };
            if to_rank > site {
                o.push_str(&format!(
                    "ERROR link above \"{level}\": {from} ({from_name}) -> {to} ({to_name})\n"
                ));
                count += 1;
            }
        }
    }
    o.push_str(&format!("{count} links above \"{level}\"\n"));
    Ok((o, count == 0))
}

pub fn check(g: &Graph) -> (String, bool) {
    let mut o = String::new();
    for (from, to) in &g.dangling {
        o.push_str(&format!("ERROR dangling link: {from} -> {to}\n"));
    }
    // Nobody routes to an API page by `when`, and most of them have no link from a guide.
    for n in g.nodes.values().filter(|n| !n.is_api()) {
        if n.when.is_empty() {
            o.push_str(&format!(
                "WARN  no `when` (agents cannot route to it): {}\n",
                n.id
            ));
        }
    }
    let linked: std::collections::BTreeSet<&String> = g.back.keys().collect();
    for (id, n) in &g.nodes {
        if !n.is_api() && !linked.contains(id) {
            o.push_str(&format!(
                "INFO  no inbound link (reachable only by search or map): {id}\n"
            ));
        }
    }
    o.push_str(&format!(
        "{} nodes, {} dangling links\n",
        g.nodes.len(),
        g.dangling.len()
    ));
    (o, g.dangling.is_empty())
}
