//! Build-time search index and query ranking (mirrors assets/search.js).
#![allow(dead_code)] // `query` and helpers are covered by unit tests; the browser uses `assets/search.js`.

use crate::config::write_if_changed;
use crate::graph::{Node, Section};
use crate::site::api::member_ids;
use crate::site::build::BuildPlan;
use crate::site::nav::NavTree;
use crate::site::page_parts::{orphan_lines, page_parts, Part};
use crate::site::tokenize::{plain_text, shard_key, tokenize};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

const CHUNK: usize = 128;
const K1: f64 = 1.2;
const B: f64 = 0.75;

#[derive(Clone, Debug)]
pub struct SectionRec {
    pub page_id: String,
    pub slug: String,
    pub page_title: String,
    pub heading: String,
    /// Number of the navigation group. `None` for a page in no group.
    pub group: Option<u16>,
    pub text: String,
    pub is_api: bool,
    pub symbol_name: String,
}

#[derive(Clone, Debug)]
struct TermPost {
    section: u32,
    impact: u16,
}

#[derive(Clone, Debug, Default)]
pub struct BuiltIndex {
    pub sections: Vec<SectionRec>,
    pub groups: Vec<String>,
    shards: BTreeMap<String, BTreeMap<String, Vec<TermPost>>>,
    #[allow(dead_code)]
    df: BTreeMap<String, usize>,
    #[allow(dead_code)]
    avgdl: f64,
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub page_id: String,
    pub slug: String,
    pub page_title: String,
    pub heading: String,
    /// Number of the navigation group. `None` for a page in no group.
    pub group: Option<u16>,
    pub text: String,
    pub score: u32,
}

/// Page id to the `id` attributes of the page. A page that is not in it is taken to have them all.
pub type PageIds = BTreeMap<String, BTreeSet<String>>;

pub fn collect_sections(plan: &BuildPlan, nav: &NavTree, page_ids: &PageIds) -> Vec<SectionRec> {
    let mut out = Vec::new();
    let mut ids: Vec<_> = plan.visible.iter().cloned().collect();
    ids.sort();
    for page_id in ids {
        let Some(node) = plan.graph.nodes.get(&page_id) else {
            continue;
        };
        if node.meta.contains_key("nav") && node.meta.get("nav") == Some(&"false".to_string()) {
            continue;
        }
        let on_page = |slug: &str| page_ids.get(&page_id).is_none_or(|ids| ids.contains(slug));
        let group = nav.group_of(&page_id).map(|i| i as u16);
        let is_api = node.is_api();
        let symbol_name = if is_api {
            node.meta
                .get("symbol")
                .cloned()
                .unwrap_or_else(|| node.title.clone())
        } else {
            String::new()
        };
        let mut push = |slug: &str, heading: &str, text: String| {
            out.push(SectionRec {
                page_id: page_id.clone(),
                slug: slug.to_string(),
                page_title: node.title.clone(),
                heading: heading.to_string(),
                group,
                text,
                is_api,
                symbol_name: symbol_name.clone(),
            });
        };
        if node.sections.is_empty() {
            push("", &node.title, plain_text(&node.lines));
            continue;
        }
        if is_api {
            for r in api_records(node, &on_page) {
                push(&r.slug, &r.heading, plain_text(&r.lines));
            }
            continue;
        }
        // The heading of the title is not in the content, so its address is the page itself.
        let mut slug = "";
        for sec in &node.sections {
            if on_page(&sec.slug) {
                slug = &sec.slug;
            }
            let heading = match sec.heading.as_str() {
                "" => &node.title,
                heading => heading,
            };
            push(slug, heading, plain_text(own_lines(node, sec)));
        }
    }
    out
}

struct Record {
    slug: String,
    heading: String,
    lines: Vec<String>,
}

/// The results of an API page. The declaration and the notes of a member are two sections with one
/// heading: the page shows them at the first address, so they are one result. Each other heading
/// with an address on the page is a result with the text up to the next heading. The orphaned
/// symbols are in none.
fn api_records(node: &Node, on_page: &dyn Fn(&str) -> bool) -> Vec<Record> {
    let lines: Vec<&str> = node.lines.iter().map(|l| l.trim_end()).collect();
    let symbol = node.meta.get("symbol").map_or("", String::as_str);
    let listed = member_ids(&node.lines.join("\n"));
    let parts = page_parts(&lines, &|id| id == symbol || listed.contains(id));
    let orphans = orphan_lines(&lines, &parts);
    let address = |slug: &str| {
        if on_page(slug) {
            slug.to_string()
        } else {
            String::new()
        }
    };

    let mut out = vec![Record {
        slug: String::new(),
        heading: node.title.clone(),
        lines: Vec::new(),
    }];
    // The first section is the title, unless the author took it away.
    let mut titled = false;
    let mut of_member: HashMap<&str, usize> = HashMap::new();
    let mut sections = node.sections.iter().peekable();
    let mut now = 0;
    // A heading of the layout is a result only when it has text of a person.
    let mut layout: Option<&Section> = None;
    for (i, line) in lines.iter().enumerate() {
        let section = sections.next_if(|s| s.start == i);
        if orphans[i] {
            // Loose text behind the orphans, without a heading, belongs to the page.
            (now, layout) = (0, None);
            continue;
        }
        let first = i == 0 || parts[i - 1] != parts[i];
        if let Part::Human(id) = parts[i] {
            let member = of_member.get(id).copied();
            if let Some(at) = member.or((id == symbol).then_some(0)).filter(|_| first) {
                (now, layout) = (at, None);
            }
        }
        if let Some(sec) = section {
            let own = matches!(parts[i], Part::Text | Part::Generated("members"));
            let heading = sec.heading.as_str();
            if !titled && sec.level == 1 && parts[i] == Part::Text {
                titled = true;
                (now, layout) = (0, None);
                out[0].slug = address(&sec.slug);
                if !heading.is_empty() {
                    out[0].heading = heading.to_string();
                }
                continue;
            }
            if own && sec.level == 3 && listed.contains(heading) {
                now = *of_member.entry(heading).or_insert_with(|| {
                    out.push(Record {
                        slug: address(&sec.slug),
                        heading: heading.to_string(),
                        lines: Vec::new(),
                    });
                    out.len() - 1
                });
                layout = None;
                continue;
            }
            if parts[i] == Part::Text
                && matches!(
                    *line,
                    "## Members" | "## Member Documentation" | "## Nested Types"
                )
            {
                layout = Some(sec);
                continue;
            }
            // A heading that the parser does not read as one is text of the section above.
            if on_page(&sec.slug) {
                let heading = if heading.is_empty() {
                    &node.title
                } else {
                    heading
                };
                out.push(Record {
                    slug: sec.slug.clone(),
                    heading: heading.to_string(),
                    lines: Vec::new(),
                });
                (now, layout) = (out.len() - 1, None);
                continue;
            }
        }
        if let Some(sec) = layout {
            let mark = line.starts_with("<!--") && line.ends_with("-->");
            if line.is_empty() || mark || matches!(parts[i], Part::Generated(_)) {
                continue;
            }
            out.push(Record {
                slug: address(&sec.slug),
                heading: sec.heading.clone(),
                lines: Vec::new(),
            });
            (now, layout) = (out.len() - 1, None);
        }
        out[now].lines.push(node.lines[i].clone());
    }
    out
}

/// The text below a heading up to the next heading. The heading has its own field.
fn own_lines<'a>(node: &'a Node, sec: &Section) -> &'a [String] {
    let end = node
        .sections
        .iter()
        .map(|s| s.start)
        .find(|start| *start > sec.start)
        .unwrap_or(node.lines.len());
    &node.lines[sec.start + 1..end]
}

pub fn build(plan: &BuildPlan, nav: &NavTree, page_ids: &PageIds) -> BuiltIndex {
    let sections = collect_sections(plan, nav, page_ids);
    let groups: Vec<String> = nav.groups.iter().map(|g| g.title.clone()).collect();
    let n = sections.len();
    let mut field_tokens: Vec<Vec<(String, f64)>> = Vec::with_capacity(n);
    let mut doc_lens = Vec::with_capacity(n);

    for (i, sec) in sections.iter().enumerate() {
        let node = &plan.graph.nodes[&sec.page_id];
        let mut weighted = Vec::new();
        let mut add = |text: &str, w: f64| {
            for t in tokenize(text) {
                weighted.push((t, w));
            }
        };
        add(&sec.page_title, 8.0);
        add(&node.id, 8.0);
        add(&sec.heading, 5.0);
        for tag in &node.tags {
            add(tag, 4.0);
        }
        add(&node.when, 4.0);
        add(&sec.text, 1.0);
        let len: f64 = weighted.iter().map(|(_, w)| w).sum();
        doc_lens.push(len);
        field_tokens.push(weighted);
        let _ = i;
    }
    let avgdl = if doc_lens.is_empty() {
        1.0
    } else {
        doc_lens.iter().sum::<f64>() / doc_lens.len() as f64
    };

    let mut df: BTreeMap<String, usize> = BTreeMap::new();
    for weighted in &field_tokens {
        let mut seen = std::collections::BTreeSet::new();
        for (t, _) in weighted {
            if seen.insert(t.clone()) {
                *df.entry(t.clone()).or_default() += 1;
            }
        }
    }

    let mut shards: BTreeMap<String, BTreeMap<String, Vec<TermPost>>> = BTreeMap::new();
    for (sec_idx, weighted) in field_tokens.iter().enumerate() {
        let mut tf: BTreeMap<String, f64> = BTreeMap::new();
        for (t, w) in weighted {
            *tf.entry(t.clone()).or_default() += w;
        }
        let doc_len = doc_lens[sec_idx];
        for (term, tf_w) in tf {
            let df_n = df.get(&term).copied().unwrap_or(0);
            let idf = ((n as f64 - df_n as f64 + 0.5) / (df_n as f64 + 0.5) + 1.0).ln();
            let num = tf_w * (K1 + 1.0);
            let den = tf_w + K1 * (1.0 - B + B * doc_len / avgdl);
            let mut impact = (idf * num / den * 16.0).round() as i64;
            if impact < 1 {
                impact = 1;
            }
            let sk = shard_key(&term);
            let shard = shards.entry(sk).or_default();
            shard.entry(term).or_default().push(TermPost {
                section: sec_idx as u32,
                impact: impact as u16,
            });
        }
    }

    BuiltIndex {
        sections,
        groups,
        shards,
        df,
        avgdl,
    }
}

pub fn write(out: &Path, index: &BuiltIndex) -> Result<(u64, Vec<String>), String> {
    let mut total_bytes: u64 = 0;
    let mut paths = Vec::new();
    let shard_names: Vec<String> = index.shards.keys().cloned().collect();
    // The sections of a page stand together, so one row for each page is enough:
    // id, title, group, API page, number of sections.
    // The group -1 is no group: only the filter "All" shows the page.
    let mut pages: Vec<(&str, &str, i32, u8, usize)> = Vec::new();
    for s in &index.sections {
        match pages.last_mut() {
            Some(p) if p.0 == s.page_id => p.4 += 1,
            _ => {
                let group = s.group.map_or(-1, i32::from);
                pages.push((&s.page_id, &s.page_title, group, s.is_api.into(), 1));
            }
        }
    }

    #[derive(Serialize)]
    struct Meta<'a> {
        v: u8,
        sections: usize,
        chunk: usize,
        groups: &'a [String],
        shards: &'a [String],
        pages: &'a [(&'a str, &'a str, i32, u8, usize)],
        bytes: u64,
    }

    for (shard_name, terms) in &index.shards {
        let mut file_terms: BTreeMap<String, Vec<[u32; 2]>> = BTreeMap::new();
        for (key, posts) in terms {
            let mut sorted = posts.clone();
            sorted.sort_by_key(|p| p.section);
            let mut prev = 0u32;
            let mut enc = Vec::new();
            for p in sorted {
                enc.push([p.section.saturating_sub(prev), p.impact as u32]);
                prev = p.section;
            }
            file_terms.insert(key.clone(), enc);
        }
        #[derive(Serialize)]
        struct TermFile<'a> {
            client: &'a BTreeMap<String, Vec<[u32; 2]>>,
        }
        let body = serde_json::to_string(&TermFile {
            client: &file_terms,
        })
        .map_err(|e| e.to_string())?;
        let js = format!("docatlas.load(\"search/terms/{shard_name}\",{body});\n");
        total_bytes += js.len() as u64;
        let path = out
            .join("_docatlas/search/terms")
            .join(format!("{shard_name}.js"));
        write_if_changed(&path, js.as_bytes())?;
        paths.push(format!("_docatlas/search/terms/{shard_name}.js"));
    }

    for (chunk_idx, chunk) in index.sections.chunks(CHUNK).enumerate() {
        let mut rows = Vec::new();
        for sec in chunk {
            rows.push((&sec.slug, &sec.heading, &sec.text));
        }
        let js = format!(
            "docatlas.load(\"search/docs/{chunk_idx}\",{});\n",
            serde_json::to_string(&rows).map_err(|e| e.to_string())?
        );
        total_bytes += js.len() as u64;
        let path = out
            .join("_docatlas/search/docs")
            .join(format!("{chunk_idx}.js"));
        write_if_changed(&path, js.as_bytes())?;
        paths.push(format!("_docatlas/search/docs/{chunk_idx}.js"));
    }

    let meta_final = Meta {
        v: 2,
        sections: index.sections.len(),
        chunk: CHUNK,
        groups: &index.groups,
        shards: &shard_names,
        pages: &pages,
        bytes: total_bytes,
    };
    let meta_js = format!(
        "docatlas.load(\"search/meta\",{});\n",
        serde_json::to_string(&meta_final).map_err(|e| e.to_string())?
    );
    total_bytes += meta_js.len() as u64;
    write_if_changed(&out.join("_docatlas/search/meta.js"), meta_js.as_bytes())?;
    paths.push("_docatlas/search/meta.js".into());
    Ok((total_bytes, paths))
}

pub fn query(index: &BuiltIndex, query: &str, limit: usize) -> Vec<SearchHit> {
    let raw: Vec<String> = tokenize(query);
    if raw.is_empty() {
        return Vec::new();
    }
    let group_filter: Option<u16> = None;

    let mut scores: BTreeMap<u32, u32> = BTreeMap::new();
    let mut mode_all = try_score(index, &raw, true, group_filter);
    if mode_all.is_empty() {
        mode_all = try_score(index, &raw, false, group_filter);
    }
    for (sec, sc) in mode_all {
        scores.insert(sec, sc);
    }

    let mut hits: Vec<(u32, u32, u32)> = scores
        .iter()
        .map(|(sec, score)| (*sec, apply_api_penalty(index, *sec, query, *score), *sec))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));

    let mut per_page: BTreeMap<String, u32> = BTreeMap::new();
    let mut out = Vec::new();
    for (sec_idx, score, _) in hits {
        let sec = &index.sections[sec_idx as usize];
        let count = per_page.entry(sec.page_id.clone()).or_default();
        if *count >= 3 {
            continue;
        }
        *count += 1;
        out.push(SearchHit {
            page_id: sec.page_id.clone(),
            slug: sec.slug.clone(),
            page_title: sec.page_title.clone(),
            heading: sec.heading.clone(),
            group: sec.group,
            text: sec.text.clone(),
            score,
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn apply_api_penalty(index: &BuiltIndex, sec_idx: u32, query: &str, score: u32) -> u32 {
    let sec = &index.sections[sec_idx as usize];
    if !sec.is_api {
        return score;
    }
    let qn = query.trim().to_lowercase();
    let sym = sec.symbol_name.to_lowercase();
    if sym == qn || sec.page_title.to_lowercase() == qn {
        return score;
    }
    ((score as f64) * 0.7).round() as u32
}

fn try_score(
    index: &BuiltIndex,
    tokens: &[String],
    require_all: bool,
    group_filter: Option<u16>,
) -> BTreeMap<u32, u32> {
    let mut acc: Option<BTreeMap<u32, u32>> = None;
    for (ti, token) in tokens.iter().enumerate() {
        let is_last = ti + 1 == tokens.len();
        let mut posts = postings_for_token(index, token, is_last);
        if let Some(g) = group_filter {
            posts.retain(|(sec, _)| index.sections[*sec as usize].group == Some(g));
        }
        if posts.is_empty() && require_all {
            return BTreeMap::new();
        }
        let mut map = BTreeMap::new();
        for (sec, imp) in posts {
            *map.entry(sec).or_default() += imp;
        }
        acc = Some(match acc {
            None => map,
            Some(prev) if require_all => intersect_add(prev, map),
            Some(prev) => union_add(prev, map),
        });
        if require_all && acc.as_ref().is_some_and(|m| m.is_empty()) {
            return BTreeMap::new();
        }
    }
    acc.unwrap_or_default()
}

fn intersect_add(a: BTreeMap<u32, u32>, b: BTreeMap<u32, u32>) -> BTreeMap<u32, u32> {
    let mut out = BTreeMap::new();
    for (k, v) in a {
        if let Some(v2) = b.get(&k) {
            out.insert(k, v + v2);
        }
    }
    out
}

fn union_add(a: BTreeMap<u32, u32>, b: BTreeMap<u32, u32>) -> BTreeMap<u32, u32> {
    let mut out = a;
    for (k, v) in b {
        *out.entry(k).or_default() += v;
    }
    out
}

fn postings_for_token(index: &BuiltIndex, token: &str, is_last: bool) -> Vec<(u32, u32)> {
    let sk = shard_key(token);
    let Some(shard) = index.shards.get(&sk) else {
        return typo_postings(index, token);
    };
    let mut out = Vec::new();
    if let Some(posts) = shard.get(token) {
        for p in posts {
            out.push((p.section, p.impact as u32));
        }
    }
    if is_last {
        for (term, posts) in shard {
            if term.starts_with(token) && term != token {
                for p in posts {
                    let imp = ((p.impact as f64) * 0.6).round() as u32;
                    out.push((p.section, imp.max(1)));
                }
            }
        }
    }
    if out.is_empty() && token.len() >= 5 {
        return typo_postings(index, token);
    }
    out
}

fn typo_postings(index: &BuiltIndex, token: &str) -> Vec<(u32, u32)> {
    if token.len() < 5 {
        return Vec::new();
    }
    let sk = shard_key(token);
    let Some(shard) = index.shards.get(&sk) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (term, posts) in shard {
        if edit_distance_le1(token, term) {
            for p in posts {
                let imp = ((p.impact as f64) * 0.4).round() as u32;
                out.push((p.section, imp.max(1)));
            }
        }
    }
    out
}

fn edit_distance_le1(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if (a.len() as i32 - b.len() as i32).abs() > 1 {
        return false;
    }
    if a.len() == b.len() {
        let mut diff = 0;
        for (ca, cb) in a.chars().zip(b.chars()) {
            if ca != cb {
                diff += 1;
                if diff > 1 {
                    return false;
                }
            }
        }
        return diff == 1;
    }
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let mut i = 0;
    let mut j = 0;
    let sc: Vec<char> = short.chars().collect();
    let lc: Vec<char> = long.chars().collect();
    let mut edits = 0;
    while i < sc.len() && j < lc.len() {
        if sc[i] == lc[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            j += 1;
        }
    }
    edits + (lc.len() - j) <= 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::{build::execute, fixture_plan};
    use std::fs;
    use std::path::Path;

    fn fixture_index() -> BuiltIndex {
        let plan = fixture_plan(Path::new("unused"));
        let registry = crate::site::api::ApiRegistry::build(&plan.graph, Default::default());
        let nav = crate::site::nav::build_nav(
            &plan.config,
            &plan.graph,
            &plan.visible,
            &registry,
            &plan.title,
        );
        build(&plan, &nav, &PageIds::new())
    }

    #[test]
    fn golden_meta_sections_and_shards() {
        let idx = fixture_index();
        assert_eq!(idx.sections.len(), 91);
        assert_eq!(idx.groups.len(), 4);
        assert!(idx.shards.contains_key("co"));
        assert!(idx.shards.contains_key("pa"));
        let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/search");
        let golden_path = out_dir.join("meta.golden.json");
        let golden = fs::read_to_string(&golden_path).expect("meta.golden.json");
        let meta_json: serde_json::Value = serde_json::from_str(&golden).expect("golden meta json");
        assert_eq!(
            meta_json["sections"].as_u64().unwrap() as usize,
            idx.sections.len()
        );
        assert_eq!(
            meta_json["shard_count"].as_u64().unwrap() as usize,
            idx.shards.len()
        );
        assert!(
            meta_json["bytes_min"].as_u64().unwrap() < 200_000,
            "sanity: fixture index stays small"
        );
    }

    #[test]
    fn ranking_queries_on_fixture() {
        let idx = fixture_index();
        let cases: &[(&str, &str)] = &[
            ("connect server", "guides/connect"),
            ("install build", "guides/install"),
            ("error codes", "reference/error-codes"),
            ("architecture overview", "architecture/overview"),
            ("write read packets", "guides/packets"),
            ("lerp vector", "guides/math"),
            ("client connect", "guides/connect"),
            ("two threads send client", "architecture/threading"),
            ("pack assets", "guides/pack-assets"),
            ("protocol systems", "architecture/systems/protocol"),
        ];
        for (q, want) in cases {
            let hits = query(&idx, q, 5);
            assert!(
                hits.iter().any(|h| h.page_id == *want),
                "query {q:?} top {:?}, expected page {want}",
                hits.iter().take(3).map(|h| &h.page_id).collect::<Vec<_>>()
            );
            assert_eq!(hits[0].page_id, *want, "query {q:?} first hit");
        }
    }

    #[test]
    fn built_fixture_writes_search_files() {
        let dir = std::env::temp_dir().join(format!("docatlas-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        execute(&fixture_plan(&dir), &mut Default::default()).unwrap();
        let meta = fs::read_to_string(dir.join("_docatlas/search/meta.js")).unwrap();
        assert!(meta.contains("\"sections\""));
        assert!(meta.contains("docatlas.load"));
        let _ = fs::remove_dir_all(&dir);
    }
}
