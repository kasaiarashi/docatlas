//! Data of the dependency map: which documents, files, namespaces and symbols depend on each other.
//! Contract: docs/design/site.md ("Dependency map"). Owner: the types by the join tasks, `build` by
//! lane `extract`.

use crate::graph::{Graph, Node};
use crate::pages::coverage::{count_symbol, page_notes};
use crate::pages::names::{FileNames, PageSymbols};
use crate::symbols::{SourceFile, Symbol, SymbolIndex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Raised only for a change that an older `map.js` cannot ignore.
pub const VERSION: u32 = 1;

/// The group of a symbol, file or namespace without a module, as on the API pages.
pub const NO_MODULE: &str = "General";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapData {
    pub v: u32,
    /// Sorted by type and id.
    pub nodes: Vec<MapNode>,
    /// Sorted, without repeats.
    pub edges: Vec<MapEdge>,
}

/// The order of the variants is the order of the nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeType {
    /// A page that a person wrote.
    Doc,
    /// `file:<SourceFile::path>`.
    File,
    /// `ns:<language>:<name>`: the files of a language whose imports name namespaces.
    Namespace,
    /// A page of `docatlas pages`.
    Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapNode {
    /// The node id of a page, which is also its address, or an id with the prefix `file:` or `ns:`.
    pub id: String,
    #[serde(rename = "type")]
    pub kind: NodeType,
    pub title: String,
    /// The navigation group of a document, else the module.
    pub group: String,
    /// Symbols with a note or a source comment. Absent for a document and without a symbol index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered: Option<u32>,
    /// Symbols that this node counts. Present exactly when `covered` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

/// `[from, to, type]`. The numbers are positions in `MapData::nodes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MapEdge(pub u32, pub u32, pub EdgeType);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeType {
    /// Document to document.
    Link,
    /// Document to symbol, or symbol to document.
    Mentions,
    /// File to file, or namespace to namespace.
    Import,
    /// Symbol to its file or namespace.
    Declared,
}

/// The languages whose imports name namespaces, so that their files are not nodes.
const NAMESPACE_LANGUAGES: &[&str] = &["csharp"];

/// The title of the namespace of a type that has none.
const GLOBAL_NAMESPACE: &str = "(global)";

/// What `build` reads.
pub struct Input<'a> {
    /// The graph after `site::gate`, so that it holds only what the build shows.
    pub graph: &'a Graph,
    /// The whole index. `build` must not name a symbol above the levels in `shown`.
    pub index: Option<&'a SymbolIndex>,
    /// Finds the symbol of a page.
    pub pages: &'a PageSymbols,
    /// The audience levels that this build shows.
    pub shown: &'a [String],
    /// Node id of a document to the title of its navigation group.
    pub groups: &'a BTreeMap<String, String>,
}

/// The map of one build. It reads the graph and the index, never a source file. A symbol counts when
/// the build has its page, so a file or a namespace without such a symbol has no node.
pub fn build(input: &Input) -> MapData {
    let mut nodes: BTreeMap<(NodeType, String), MapNode> = input
        .graph
        .nodes
        .values()
        .map(|n| {
            let kind = if n.is_api() {
                NodeType::Symbol
            } else {
                NodeType::Doc
            };
            let group = match kind {
                NodeType::Symbol => n.meta.get("module").cloned(),
                _ => input.groups.get(&n.id).cloned(),
            };
            let node = MapNode {
                id: n.id.clone(),
                kind,
                title: n.title.clone(),
                group: match kind {
                    NodeType::Doc => group.unwrap_or_default(),
                    _ => group
                        .filter(|g| !g.is_empty())
                        .unwrap_or_else(|| NO_MODULE.to_string()),
                },
                covered: None,
                total: None,
            };
            ((kind, n.id.clone()), node)
        })
        .collect();

    // Edges by id, until each node has its position.
    let mut edges: BTreeSet<(&str, String, EdgeType)> = BTreeSet::new();
    for (from, targets) in &input.graph.out {
        for to in targets {
            let (Some(a), Some(b)) = (input.graph.nodes.get(from), input.graph.nodes.get(to))
            else {
                continue;
            };
            let kind = match (a.is_api(), b.is_api()) {
                (false, false) => EdgeType::Link,
                // A note that names another symbol says nothing about documents.
                (true, true) => continue,
                _ => EdgeType::Mentions,
            };
            edges.insert((from, to.clone(), kind));
        }
    }
    let mut imports = Vec::new();
    if let Some(index) = input.index {
        imports = add_symbols(input, index, &mut nodes, &mut edges);
    }

    let nodes: Vec<MapNode> = nodes.into_values().collect();
    let position: BTreeMap<&str, u32> =
        (0..).zip(&nodes).map(|(i, n)| (n.id.as_str(), i)).collect();
    // A target without a node gives no edge, and so is not named.
    let mut edges: Vec<MapEdge> = edges
        .iter()
        .map(|(a, b, kind)| (*a, b.as_str(), *kind))
        .chain(
            imports
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str(), EdgeType::Import)),
        )
        .filter(|(a, b, _)| a != b)
        .filter_map(|(a, b, kind)| Some(MapEdge(*position.get(a)?, *position.get(b)?, kind)))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    MapData {
        v: VERSION,
        nodes,
        edges,
    }
}

/// A file or a namespace while its symbols are counted.
#[derive(Default)]
struct Container<'a> {
    covered: u32,
    total: u32,
    /// The smallest, so that the order of the index does not matter.
    title: Option<&'a str>,
    group: Option<&'a str>,
}

impl<'a> Container<'a> {
    fn count(&mut self, has_text: bool, title: &'a str, module: &'a str) {
        let smaller = |old: Option<&'a str>, new: &'a str| match old {
            Some(old) if new.is_empty() || old <= new => Some(old),
            _ => Some(new).filter(|n| !n.is_empty()),
        };
        self.total += 1;
        self.covered += u32::from(has_text);
        self.title = smaller(self.title, title);
        self.group = smaller(self.group, module);
    }
}

/// Adds the numbers of the symbol pages, the file and namespace nodes and the `declared` edges.
/// Returns the `import` edges, whose ends may have no node.
fn add_symbols<'a>(
    input: &Input<'a>,
    index: &'a SymbolIndex,
    nodes: &mut BTreeMap<(NodeType, String), MapNode>,
    edges: &mut BTreeSet<(&'a str, String, EdgeType)>,
) -> Vec<(String, String)> {
    let shown = |s: &Symbol| input.shown.contains(&s.audience);
    let files: HashMap<&str, &SourceFile> =
        index.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let types: HashMap<(&str, &str), &Symbol> = index
        .symbols
        .iter()
        .map(|s| ((s.language.as_str(), s.qualified_name.as_str()), s))
        .collect();

    // One page for each symbol: the one with the file name of `docatlas pages`, else the first.
    let names = FileNames::from_symbols(&index.symbols);
    let mut pages: BTreeMap<usize, &'a Node> = BTreeMap::new();
    for node in input.graph.nodes.values() {
        let Some(i) = input.pages.of_page(node) else {
            continue;
        };
        let file = names.file_name(&index.symbols[i]);
        let own = node.id.rsplit('/').next() == file.strip_suffix(".md");
        if own || !pages.contains_key(&i) {
            pages.insert(i, node);
        }
    }

    let mut containers: BTreeMap<(NodeType, String), Container> = BTreeMap::new();
    // The namespaces that the shown symbols of a file are in.
    let mut namespaces: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (i, page) in pages {
        let top = &index.symbols[i];
        if !shown(top) {
            continue;
        }
        let namespace = NAMESPACE_LANGUAGES
            .contains(&top.language.as_str())
            .then(|| namespace_of(top, &types));
        let notes = page_notes(&page.lines.join("\n"));
        let entries = count_symbol(top, shown, &notes);
        let covered = entries.iter().filter(|e| e.has_text).count();
        if let Some(node) = nodes.get_mut(&(NodeType::Symbol, page.id.clone())) {
            node.covered = Some(covered as u32);
            node.total = Some(entries.len() as u32);
        }
        for entry in entries {
            let path = entry.symbol.source.file.as_str();
            let module = files.get(path).map_or("", |f| f.module.as_str());
            let (kind, id, title) = match namespace {
                Some(name) => {
                    let id = format!("ns:{}:{name}", top.language);
                    namespaces.entry(path).or_default().insert(id.clone());
                    let title = if name.is_empty() {
                        GLOBAL_NAMESPACE
                    } else {
                        name
                    };
                    (NodeType::Namespace, id, title)
                }
                None => {
                    let header = entry.symbol.header.as_str();
                    let title = if header.is_empty() { path } else { header };
                    (NodeType::File, format!("file:{path}"), title)
                }
            };
            edges.insert((page.id.as_str(), id.clone(), EdgeType::Declared));
            containers
                .entry((kind, id))
                .or_default()
                .count(entry.has_text, title, module);
        }
    }

    for ((kind, id), c) in containers {
        let node = MapNode {
            id: id.clone(),
            kind,
            title: c.title.unwrap_or_default().to_string(),
            group: c.group.unwrap_or(NO_MODULE).to_string(),
            covered: Some(c.covered),
            total: Some(c.total),
        };
        nodes.insert((kind, id), node);
    }

    let mut imports = Vec::new();
    for file in &index.files {
        if NAMESPACE_LANGUAGES.contains(&file.language.as_str()) {
            for from in namespaces.get(file.path.as_str()).into_iter().flatten() {
                for import in &file.imports {
                    let to = format!("ns:{}:{}", file.language, import.target);
                    imports.push((from.clone(), to));
                }
            }
        } else {
            for path in file.imports.iter().filter_map(|i| i.path.as_ref()) {
                imports.push((format!("file:{}", file.path), format!("file:{path}")));
            }
        }
    }
    imports
}

/// The namespace of the outermost type around `symbol`, empty for the global one.
fn namespace_of<'a>(symbol: &'a Symbol, types: &HashMap<(&str, &str), &'a Symbol>) -> &'a str {
    let mut outer = symbol.qualified_name.as_str();
    let mut around = symbol.enclosing_type.as_str();
    // A type around is shorter than the type in it: this ends.
    while !around.is_empty() && around.len() < outer.len() {
        outer = around;
        around = types
            .get(&(symbol.language.as_str(), outer))
            .map_or("", |s| s.enclosing_type.as_str());
    }
    outer
        .rsplit_once('.')
        .map_or("", |(namespace, _)| namespace)
}

impl MapData {
    /// Checks the rules that the map page relies on.
    #[cfg(test)]
    pub fn validate(&self) -> Result<(), String> {
        use EdgeType::*;
        use NodeType::*;
        if self.v != VERSION {
            return Err(format!("map data: version {}", self.v));
        }
        let key = |n: &MapNode| (n.kind, n.id.clone());
        if !self.nodes.windows(2).all(|w| key(&w[0]) < key(&w[1])) {
            return Err("map data: nodes are not sorted by type and id, or one repeats".into());
        }
        if !self.edges.windows(2).all(|w| w[0] < w[1]) {
            return Err("map data: edges are not sorted, or one repeats".into());
        }
        for n in &self.nodes {
            let prefix = match n.kind {
                File => n.id.starts_with("file:"),
                Namespace => n.id.starts_with("ns:"),
                _ => true,
            };
            let counts = match (n.covered, n.total) {
                (None, None) => true,
                (Some(c), Some(t)) => n.kind != Doc && c <= t && t > 0,
                _ => false,
            };
            if !prefix || !counts {
                return Err(format!("map data: wrong node {n:?}"));
            }
        }
        for e in &self.edges {
            let kind = |i: u32| self.nodes.get(i as usize).map(|n| n.kind);
            let (Some(a), Some(b)) = (kind(e.0), kind(e.1)) else {
                return Err(format!("map data: {e:?} names no node"));
            };
            let ok = matches!(
                (e.2, a, b),
                (Link, Doc, Doc)
                    | (Mentions, Doc, Symbol)
                    | (Mentions, Symbol, Doc)
                    | (Import, File, File)
                    | (Import, Namespace, Namespace)
                    | (Declared, Symbol, File)
                    | (Declared, Symbol, Namespace)
            );
            if !ok || e.0 == e.1 {
                return Err(format!("map data: {e:?} joins {a:?} and {b:?}"));
            }
        }
        Ok(())
    }
}

/// tests/fixtures/map-data.json: every type of node and edge, three languages.
#[cfg(test)]
pub fn fixture() -> MapData {
    let text = include_str!("../../tests/fixtures/map-data.json");
    serde_json::from_str(text).unwrap()
}

/// A map with `n` nodes (at least 10) in modules of 25 files, for tests of the group view.
#[cfg(test)]
pub fn synthetic(n: usize) -> MapData {
    let (docs, files) = (n / 10, n * 3 / 10);
    let symbols = n - docs - files;
    let node = |id: String, kind, group: String, count: Option<(u32, u32)>| MapNode {
        title: id.clone(),
        id,
        kind,
        group,
        covered: count.map(|c| c.0),
        total: count.map(|c| c.1),
    };
    let module = |i: usize| format!("Module{:03}", i % files / 25);
    // Numbers with leading zeros sort like the numbers.
    let nodes = (0..docs)
        .map(|i| {
            node(
                format!("guides/g{i:06}"),
                NodeType::Doc,
                "Guides".into(),
                None,
            )
        })
        .chain((0..files).map(|i| {
            let count = (i as u32 % 5, 4);
            let count = (count.0.min(count.1), count.1);
            node(
                format!("file:src/f{i:06}.h"),
                NodeType::File,
                module(i),
                Some(count),
            )
        }))
        .chain((0..symbols).map(|i| {
            node(
                format!("api/S{i:06}"),
                NodeType::Symbol,
                module(i),
                Some((i as u32 % 2, 1)),
            )
        }))
        .collect();
    let at = |i: usize| i as u32;
    let mut edges: Vec<MapEdge> = (1..docs)
        .map(|i| MapEdge(at(i), at(i / 2), EdgeType::Link))
        .chain((0..docs).map(|i| {
            MapEdge(
                at(i),
                at(docs + files + i * 7 % symbols),
                EdgeType::Mentions,
            )
        }))
        .chain((1..files).map(|i| MapEdge(at(docs + i), at(docs + i / 3), EdgeType::Import)))
        .chain((0..symbols).map(|i| {
            MapEdge(
                at(docs + files + i),
                at(docs + i % files),
                EdgeType::Declared,
            )
        }))
        .collect();
    edges.sort_unstable();
    MapData {
        v: VERSION,
        nodes,
        edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::parse_node;
    use crate::pages::coverage::CoverageReport;
    use crate::symbols::{Import, SCHEMA_VERSION};
    use std::path::Path;

    #[test]
    fn the_fixture_has_every_type_and_three_languages() {
        let map = fixture();
        map.validate().unwrap();
        let kinds: BTreeSet<_> = map.nodes.iter().map(|n| n.kind).collect();
        assert_eq!(kinds.len(), 4);
        let edges: BTreeSet<_> = map
            .edges
            .iter()
            .map(|e| (map.nodes[e.0 as usize].kind, e.2))
            .collect();
        for e in [
            (NodeType::Doc, EdgeType::Link),
            (NodeType::Doc, EdgeType::Mentions),
            (NodeType::Symbol, EdgeType::Mentions),
            (NodeType::File, EdgeType::Import),
            (NodeType::Namespace, EdgeType::Import),
            (NodeType::Symbol, EdgeType::Declared),
        ] {
            assert!(edges.contains(&e), "no {e:?}");
        }
        for part in [".h", ".lua", "ns:csharp:"] {
            assert!(map.nodes.iter().any(|n| n.id.contains(part)), "no {part}");
        }
        // The order of the keys and the short form of an edge are part of the contract.
        let text = include_str!("../../tests/fixtures/map-data.json");
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            serde_json::to_string(&map).unwrap(),
            serde_json::to_string(&value).unwrap()
        );
    }

    #[test]
    fn a_large_map_comes_from_the_helper() {
        for n in [10, 301, 1000] {
            let map = synthetic(n);
            assert_eq!(map.nodes.len(), n);
            map.validate().unwrap();
        }
    }

    const LEVELS: &[&str] = &["public", "internal"];

    fn fixtures() -> (Graph, SymbolIndex) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let graph = Graph::load(&root.join("graph")).unwrap();
        let index =
            SymbolIndex::from_json(include_str!("../../tests/fixtures/symbols.json")).unwrap();
        (graph, index)
    }

    /// `build` with each guide in the group "Guides" when it is below `guides/`.
    fn map_of(graph: &Graph, index: Option<&SymbolIndex>, shown: &[&str]) -> MapData {
        let pages = index.map(PageSymbols::new).unwrap_or_default();
        let shown: Vec<String> = shown.iter().map(|s| s.to_string()).collect();
        let groups = graph
            .nodes
            .keys()
            .filter(|id| id.starts_with("guides/"))
            .map(|id| (id.clone(), "Guides".to_string()))
            .collect();
        let map = build(&Input {
            graph,
            index,
            pages: &pages,
            shown: &shown,
            groups: &groups,
        });
        map.validate().unwrap();
        map
    }

    fn edges(map: &MapData, kind: EdgeType) -> Vec<(&str, &str)> {
        let id = |i: u32| map.nodes[i as usize].id.as_str();
        map.edges
            .iter()
            .filter(|e| e.2 == kind)
            .map(|e| (id(e.0), id(e.1)))
            .collect()
    }

    fn node<'a>(map: &'a MapData, id: &str) -> &'a MapNode {
        map.nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    }

    fn bytes(map: &MapData) -> String {
        serde_json::to_string_pretty(map).unwrap() + "\n"
    }

    /// Run with `DOCATLAS_BLESS=1` to write the golden file again.
    #[test]
    fn the_map_of_the_fixture_graph_is_golden() {
        let (graph, index) = fixtures();
        let map = map_of(&graph, Some(&index), LEVELS);
        let text = bytes(&map);
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/depmap.json");
        if std::env::var_os("DOCATLAS_BLESS").is_some() {
            std::fs::write(&golden, &text).unwrap();
        }
        let expected = std::fs::read_to_string(golden).unwrap();
        assert_eq!(text, expected.replace("\r\n", "\n"));
        assert_eq!(bytes(&map_of(&graph, Some(&index), LEVELS)), text);
    }

    #[test]
    fn each_type_of_edge_comes_from_the_fixture_graph() {
        let (graph, index) = fixtures();
        let map = map_of(&graph, Some(&index), LEVELS);
        let has = |kind, from, to| assert!(edges(&map, kind).contains(&(from, to)), "{from} {to}");
        has(EdgeType::Link, "guides/connect", "reference/error-codes");
        has(EdgeType::Mentions, "guides/connect", "api/Atlas.Net.Client");
        let client = "file:source/Net/include/atlas/net/Client.h";
        has(EdgeType::Declared, "api/Atlas.Net.Client", client);
        let packet = "file:source/Net/include/atlas/net/Packet.h";
        has(EdgeType::Import, client, packet);
        assert_eq!(node(&map, client).title, "atlas/net/Client.h");
        assert_eq!(node(&map, client).group, "Net");
        assert_eq!(node(&map, "guides/connect").group, "Guides");
        // `<cstdint>` and `import json` name no file of the index.
        let text = bytes(&map);
        assert!(
            !text.contains("cstdint") && !text.contains("json\""),
            "{text}"
        );

        let plain = map_of(&graph, None, LEVELS);
        assert_eq!(plain.nodes.len(), graph.nodes.len());
        assert!(plain.nodes.iter().all(|n| n.total.is_none()));
        assert_eq!(edges(&plain, EdgeType::Link), edges(&map, EdgeType::Link));
    }

    #[test]
    fn the_totals_are_those_of_docatlas_coverage() {
        let (graph, index) = fixtures();
        let map = map_of(&graph, Some(&index), LEVELS);
        let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/graph/api");
        let report = CoverageReport::evaluate(&index, &pages, None, &[]).unwrap();
        let summary = report.format_summary(false);
        for kinds in [
            &[NodeType::Symbol][..],
            &[NodeType::File, NodeType::Namespace],
        ] {
            let of = || map.nodes.iter().filter(|n| kinds.contains(&n.kind));
            let total: u32 = of().filter_map(|n| n.total).sum();
            let covered: u32 = of().filter_map(|n| n.covered).sum();
            assert!(
                summary.contains(&format!("of {total} symbols documented")),
                "{total}: {summary}"
            );
            assert!(
                summary.contains(&format!("With a comment or a note: {covered}\n")),
                "{covered}: {summary}"
            );
        }
    }

    #[test]
    fn a_public_build_names_nothing_that_is_gated() {
        let (mut graph, mut index) = fixtures();
        // Every symbol of one header is internal, so the header must not be there.
        let hidden = "source/Core/include/atlas/core/Assert.h";
        for s in &mut index.symbols {
            if s.source.file == hidden {
                s.audience = "internal".into();
                for m in &mut s.members {
                    m.audience = "internal".into();
                }
            }
        }
        // `site::gate` is private to the site: remove the pages that it removes, those above the
        // level.
        let pages = PageSymbols::new(&index);
        graph.nodes.retain(|_, n| {
            !n.is_api()
                || pages
                    .of_page(n)
                    .is_some_and(|i| index.symbols[i].audience == LEVELS[0])
        });
        graph.link();
        let map = map_of(&graph, Some(&index), &LEVELS[..1]);
        let text = bytes(&map);
        for word in [
            "Assert",
            "ATLAS_CHECK",
            "ATLAS_VERSION",
            "PacketHeader",
            "cmath",
            "cstdint",
            "json\"",
        ] {
            assert!(!text.contains(word), "{word}: {text}");
        }
        // The other files stay, and count only what is public.
        let packet = node(&map, "file:source/Net/include/atlas/net/Packet.h");
        let all = map_of(&fixtures().0, Some(&fixtures().1), LEVELS);
        let before = node(&all, &packet.id);
        assert!(packet.total < before.total, "{packet:?} {before:?}");
    }

    #[test]
    fn a_shuffled_index_gives_the_same_bytes() {
        let (graph, mut index) = fixtures();
        let expected = bytes(&map_of(&graph, Some(&index), LEVELS));
        index.files.reverse();
        index.files.rotate_left(2);
        index.symbols.reverse();
        index.symbols.rotate_left(7);
        for f in &mut index.files {
            f.imports.reverse();
        }
        for s in &mut index.symbols {
            s.members.reverse();
        }
        assert_eq!(bytes(&map_of(&graph, Some(&index), LEVELS)), expected);
    }

    fn file(path: &str, language: &str, imports: &[(&str, Option<&str>)]) -> SourceFile {
        SourceFile {
            path: path.into(),
            language: language.into(),
            module: String::new(),
            imports: imports
                .iter()
                .map(|(target, path)| Import {
                    target: target.to_string(),
                    path: path.map(str::to_string),
                })
                .collect(),
        }
    }

    fn symbol(name: &str, language: &str, path: &str) -> Symbol {
        let text = format!(
            r#"{{"id":"{name}","kind":"class","name":"{name}","qualified_name":"{name}",
            "language":"{language}","source":{{"file":"{path}","line":1}},"signature":"x",
            "audience":"public"}}"#
        );
        serde_json::from_str(&text).unwrap()
    }

    /// An index and a graph with one page `api/<name>` for each symbol.
    fn project(files: Vec<SourceFile>, symbols: Vec<Symbol>) -> (Graph, SymbolIndex) {
        let mut graph = Graph::default();
        for s in &symbols {
            let path = Path::new("/r/api").join(format!("{}.md", s.qualified_name));
            let text = format!("---\nsymbol: {}\n---\n", s.qualified_name);
            let page = parse_node(Path::new("/r"), &path, &text);
            graph.nodes.insert(page.id.clone(), page);
        }
        graph.link();
        let index = SymbolIndex {
            diagnostics: Vec::new(),
            schema_version: SCHEMA_VERSION,
            generator: String::new(),
            files,
            symbols,
        };
        (graph, index)
    }

    #[test]
    fn a_csharp_using_joins_two_namespaces() {
        let mut nested = symbol("A.B.Outer.Inner", "csharp", "one.cs");
        nested.enclosing_type = "A.B.Outer".into();
        let (graph, index) = project(
            vec![
                file("global.cs", "csharp", &[("A.B", None)]),
                file(
                    "one.cs",
                    "csharp",
                    &[("C", None), ("System", None), ("A.B", None)],
                ),
                file("two.cs", "csharp", &[("A.B", None)]),
            ],
            vec![
                symbol("A.B.Outer", "csharp", "one.cs"),
                nested,
                symbol("C.Other", "csharp", "two.cs"),
                symbol("Top", "csharp", "global.cs"),
            ],
        );
        let map = map_of(&graph, Some(&index), LEVELS);
        assert_eq!(
            edges(&map, EdgeType::Import),
            [
                ("ns:csharp:", "ns:csharp:A.B"),
                ("ns:csharp:A.B", "ns:csharp:C"),
                ("ns:csharp:C", "ns:csharp:A.B"),
            ]
        );
        assert_eq!(node(&map, "ns:csharp:").title, "(global)");
        assert_eq!(node(&map, "ns:csharp:A.B").total, Some(2));
        assert_eq!(node(&map, "ns:csharp:A.B").group, NO_MODULE);
        assert!(edges(&map, EdgeType::Declared).contains(&("api/A.B.Outer.Inner", "ns:csharp:A.B")));
        assert!(map.nodes.iter().all(|n| n.kind != NodeType::File));
        assert!(!bytes(&map).contains("System"));
    }

    #[test]
    fn a_lua_require_an_import_cycle_and_a_self_import() {
        let (graph, index) = project(
            vec![
                file("a.lua", "lua", &[("b", Some("b.lua"))]),
                file(
                    "b.lua",
                    "lua",
                    &[
                        ("a", Some("a.lua")),
                        ("b", Some("b.lua")),
                        ("empty", Some("empty.lua")),
                        ("gone", None),
                    ],
                ),
                file("empty.lua", "lua", &[("a", Some("a.lua"))]),
            ],
            vec![symbol("a", "lua", "a.lua"), symbol("b", "lua", "b.lua")],
        );
        let map = map_of(&graph, Some(&index), LEVELS);
        assert_eq!(
            edges(&map, EdgeType::Import),
            [("file:a.lua", "file:b.lua"), ("file:b.lua", "file:a.lua")]
        );
        // A file that declares nothing has no node.
        let text = bytes(&map);
        assert!(!text.contains("empty") && !text.contains("gone"), "{text}");
    }

    #[test]
    fn a_member_in_a_second_file_counts_there() {
        let mut top = symbol("A.P", "cpp", "a.h");
        let mut member = symbol("A.P.F", "cpp", "b.h");
        member.comment = "Text.".into();
        top.members.push(member);
        let files = vec![file("a.h", "cpp", &[]), file("b.h", "cpp", &[])];
        let (graph, index) = project(files, vec![top]);
        let map = map_of(&graph, Some(&index), LEVELS);
        let count = |id| (node(&map, id).covered, node(&map, id).total);
        assert_eq!(count("file:a.h"), (Some(0), Some(1)));
        assert_eq!(count("file:b.h"), (Some(1), Some(1)));
        assert_eq!(count("api/A.P"), (Some(1), Some(2)));
        assert_eq!(edges(&map, EdgeType::Declared).len(), 2);
    }
}
