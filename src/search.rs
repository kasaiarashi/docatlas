//! Ranked search over nodes and sections. Pure token matching with idf weights.

use crate::graph::{Graph, Node};
use std::collections::BTreeMap;

pub struct Hit {
    pub id: String,
    pub score: f64,
    /// Best matching sections, best first: (slug, heading).
    pub sections: Vec<(String, String)>,
}

const STOP: &[&str] = &[
    "the", "and", "for", "are", "with", "how", "what", "when", "which", "that", "this", "from",
    "into", "does", "not", "use", "can", "you", "your", "all", "any",
];

pub fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .map(|t| t.to_lowercase())
        .filter(|t| t.len() >= 2 && !STOP.contains(&t.as_str()))
        .collect()
}

fn tf(tokens: &[String], q: &str) -> f64 {
    tokens.iter().filter(|t| t.as_str() == q).count() as f64
}

struct Index {
    title: Vec<String>,
    tags: Vec<String>,
    when: Vec<String>,
    heads: Vec<String>,
    body: Vec<String>,
}

fn index(n: &Node) -> Index {
    let mut heads = Vec::new();
    for s in &n.sections {
        heads.extend(tokens(&s.heading));
    }
    let mut title = tokens(&n.title);
    title.extend(tokens(&n.id));
    Index {
        title,
        tags: n.tags.iter().flat_map(|t| tokens(t)).collect(),
        when: tokens(&n.when),
        heads,
        body: tokens(&n.lines.join("\n")),
    }
}

pub fn search(g: &Graph, query: &str, limit: usize) -> Vec<Hit> {
    let q: Vec<String> = tokens(query);
    if q.is_empty() {
        return Vec::new();
    }
    let idx: BTreeMap<&String, Index> = g.nodes.iter().map(|(id, n)| (id, index(n))).collect();
    let total = g.nodes.len() as f64;
    let mut idf: BTreeMap<&str, f64> = BTreeMap::new();
    for t in &q {
        let df = idx
            .values()
            .filter(|i| {
                [&i.title, &i.tags, &i.when, &i.heads, &i.body]
                    .iter()
                    .any(|f| f.iter().any(|x| x == t))
            })
            .count() as f64;
        idf.insert(t.as_str(), (1.0 + total / (1.0 + df)).ln());
    }

    let mut hits = Vec::new();
    for (id, n) in &g.nodes {
        let i = &idx[id];
        let mut score = 0.0;
        for t in &q {
            let w = idf[t.as_str()];
            score += w
                * (5.0 * tf(&i.title, t).min(2.0)
                    + 4.0 * tf(&i.tags, t).min(2.0)
                    + 4.0 * tf(&i.when, t).min(2.0)
                    + 3.0 * tf(&i.heads, t).min(3.0)
                    + (1.0 + tf(&i.body, t)).ln());
        }
        if score <= 0.0 {
            continue;
        }
        let mut secs: Vec<(f64, &str, &str)> = Vec::new();
        for s in &n.sections {
            let head = tokens(&s.heading);
            let body = tokens(&n.lines[s.start..s.end].join("\n"));
            let sc: f64 = q
                .iter()
                .map(|t| {
                    idf[t.as_str()] * (3.0 * tf(&head, t).min(2.0) + (1.0 + tf(&body, t)).ln())
                })
                .sum();
            if sc > 0.0 {
                secs.push((sc, &s.slug, &s.heading));
            }
        }
        secs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let sections = secs
            .iter()
            .take(3)
            .map(|s| (s.1.to_string(), s.2.to_string()))
            .collect();
        hits.push(Hit {
            id: id.clone(),
            score,
            sections,
        });
    }
    hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap().then(a.id.cmp(&b.id)));
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::parse_node;
    use std::path::Path;

    fn graph(docs: &[(&str, &str)]) -> Graph {
        let mut g = Graph::default();
        for (id, text) in docs {
            let p = Path::new("/r").join(format!("{id}.md"));
            let n = parse_node(Path::new("/r"), &p, text);
            g.nodes.insert(n.id.clone(), n);
        }
        g
    }

    #[test]
    fn ranks_by_when_and_title() {
        let g = graph(&[
            (
                "perforce",
                "---\nwhen: you submit a changelist\n---\n# Perforce\nsync -s\n",
            ),
            (
                "build",
                "---\nwhen: you build a target\n---\n# Build\ncbt build\n",
            ),
        ]);
        let h = search(&g, "submit changelist", 5);
        assert_eq!(h[0].id, "perforce");
        let h = search(&g, "build target", 5);
        assert_eq!(h[0].id, "build");
        assert!(search(&g, "zzzz", 5).is_empty());
    }
}
