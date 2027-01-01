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

/// The share of its score that an API page keeps when the query does not name its symbol.
/// A name matches in the title, the id and each member heading, so that a class page can get twice
/// the score of a guide with the same words in its title and `when`.
const API_WEIGHT: f64 = 0.25;

/// True when the query names the symbol of the page or a member of it: `Client`, `Net::Client`,
/// `Client::Connect`, `door.open`, `npc:say`. In a longer query only a word that looks like code
/// counts. A generic type has its arity in the name (``List`1``), but nobody types it.
fn names_symbol(words: &[&str], n: &Node) -> bool {
    let Some(symbol) = n.meta.get("symbol") else {
        return false;
    };
    let plain = |name: &str| {
        let mut parts = name.split('`');
        let mut out = parts.next().unwrap_or_default().to_lowercase();
        for part in parts {
            out.push_str(
                &part
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .to_lowercase(),
            );
        }
        out
    };
    let is_tail = |full: &str, word: &str| {
        // Lua calls a method with `:`, and its id has a dot.
        let word = match word.split_once(':') {
            Some((table, name)) if !name.contains(':') => format!("{table}.{name}"),
            _ => word.to_string(),
        };
        let (full, word) = (plain(full), plain(&word));
        full.strip_suffix(&word)
            .is_some_and(|head| head.is_empty() || head.ends_with("::") || head.ends_with('.'))
    };
    words.iter().any(|w| {
        let code = w.contains([':', '.', '_']) || w.chars().skip(1).any(char::is_uppercase);
        if !code && words.len() > 1 {
            return false;
        }
        is_tail(symbol, w)
            || n.sections
                .iter()
                .any(|s| is_tail(s.heading.split('(').next().unwrap_or_default(), w))
    })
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
    let words: Vec<&str> = query
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_'))
        .filter(|w| !w.is_empty())
        .collect();
    let idx: Vec<(&Node, Index)> = g.listed().map(|n| (n, index(n))).collect();
    let total = idx.len() as f64;
    let mut idf: BTreeMap<&str, f64> = BTreeMap::new();
    for t in &q {
        let df = idx
            .iter()
            .filter(|(_, i)| {
                [&i.title, &i.tags, &i.when, &i.heads, &i.body]
                    .iter()
                    .any(|f| f.iter().any(|x| x == t))
            })
            .count() as f64;
        idf.insert(t.as_str(), (1.0 + total / (1.0 + df)).ln());
    }

    let mut hits = Vec::new();
    for (n, i) in &idx {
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
        if n.is_api() && !names_symbol(&words, n) {
            score *= API_WEIGHT;
        }
        hits.push((score, *n));
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    hits.truncate(limit);
    hits.into_iter()
        .map(|(score, n)| Hit {
            id: n.id.clone(),
            score,
            sections: best_sections(n, &q, &idf),
        })
        .collect()
}

/// The three sections that match best: (slug, heading).
fn best_sections(n: &Node, q: &[String], idf: &BTreeMap<&str, f64>) -> Vec<(String, String)> {
    let mut secs: Vec<(f64, &str, &str)> = Vec::new();
    for s in &n.sections {
        let head = tokens(&s.heading);
        let body = tokens(&n.lines[s.start..s.end].join("\n"));
        let sc: f64 = q
            .iter()
            .map(|t| idf[t.as_str()] * (3.0 * tf(&head, t).min(2.0) + (1.0 + tf(&body, t)).ln()))
            .sum();
        if sc > 0.0 {
            secs.push((sc, &s.slug, &s.heading));
        }
    }
    secs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    secs.iter()
        .take(3)
        .map(|s| (s.1.to_string(), s.2.to_string()))
        .collect()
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

    #[test]
    fn a_name_of_each_language_finds_its_page_before_a_guide() {
        let page =
            |s: &str, m: &str| format!("---\nsymbol: {s}\n---\n# {s}\n## Members\n### {s}.{m}\n");
        let (list, door) = (page("Atlas.PagedList`1", "Add(T)"), page("door", "open(_)"));
        let guide = "---\ntitle: Open a door with PagedList\nwhen: door open paged PagedList add\n---\n# Open a door with PagedList\ndoor.open PagedList\n";
        let g = graph(&[
            ("api/Atlas.PagedList-1", &list),
            ("api/door", &door),
            ("guides/door", guide),
        ]);
        let names = |q: &str, id: &str| {
            let words: Vec<&str> = q.split(' ').collect();
            names_symbol(&words, &g.nodes[id])
        };
        for q in [
            "PagedList",
            "Atlas.PagedList",
            "PagedList.Add",
            "PagedList`1",
            "fill PagedList",
        ] {
            assert!(names(q, "api/Atlas.PagedList-1"), "{q}");
        }
        for q in ["door", "door.open", "door:open", "call door.open here"] {
            assert!(names(q, "api/door"), "{q}");
        }
        assert!(!names("open a door", "api/door"));
        assert_eq!(search(&g, "open a door", 5)[0].id, "guides/door");
    }

    /// 3,000 class pages repeat the words of the task in names, members and comments.
    #[test]
    fn a_guide_beats_3000_api_pages_unless_the_query_names_a_symbol() {
        let mut docs: Vec<(String, String)> = (0..3000)
            .map(|i| {
                let c = format!("eng::Client{i}");
                let page = format!(
                    "---\nsymbol: {c}\n---\n# {c}\nConnect a client to a server.\n## Members\n### {c}::Connect(Server)\nConnect the client to the server.\n### {c}::connect_client_server()\n### {c}::SendPacket()\n"
                );
                (format!("api/eng.Client{i}"), page)
            })
            .collect();
        docs.push((
            "guides/connect".into(),
            "---\ntitle: Connect to a server\nwhen: you open a client connection\n---\n# Connect to a server\nCreate the client.\n".into(),
        ));
        let refs: Vec<(&str, &str)> = docs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mut g = graph(&refs);
        for q in ["connect client to server", "how do I connect to the server"] {
            assert_eq!(search(&g, q, 5)[0].id, "guides/connect", "{q}");
        }
        for q in [
            "Client42",
            "eng::Client42",
            "Client42::Connect",
            "connect with Client42",
        ] {
            assert_eq!(search(&g, q, 5)[0].id, "api/eng.Client42", "{q}");
        }
        g.hide_api = true;
        assert!(search(&g, "Client42", 5).is_empty());
        assert_eq!(search(&g, "connect client", 5).len(), 1);
    }
}
