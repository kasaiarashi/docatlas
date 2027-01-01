//! Dependency map page (`_docatlas/map.html`). Contract: docs/design/site.md §Dependency map.

use crate::config::Config;
use crate::depmap::{self, EdgeType, Input, MapData, MapEdge, MapNode, NodeType};
use crate::site::api::ApiRegistry;
use crate::site::build::{self, write_asset, BuildPlan};
use crate::site::nav::{NavItem, NavTree};
use crate::site::paths::{html_file, page_href, root_prefix};
use crate::site::template::{escape_html, render};
use std::collections::{BTreeMap, BTreeSet};

pub const MAP_PAGE_ID: &str = "_docatlas/map";

const MAX_TABLE_ROWS: usize = 500;
/// More nodes than this are shown as groups, and never more than this at once.
const NODE_LIMIT: usize = 300;
/// Each view: which node and edge types it shows.
const VIEWS: &[MapView] = &[
    MapView {
        id: "documents",
        label: "Documents",
        nodes: &[NodeType::Doc],
        edges: &[EdgeType::Link],
    },
    MapView {
        id: "includes",
        label: "Includes",
        nodes: &[NodeType::File, NodeType::Namespace],
        edges: &[EdgeType::Import],
    },
    MapView {
        id: "documents-and-code",
        label: "Documents and code",
        nodes: &[
            NodeType::Doc,
            NodeType::File,
            NodeType::Namespace,
            NodeType::Symbol,
        ],
        edges: &[
            EdgeType::Link,
            EdgeType::Mentions,
            EdgeType::Import,
            EdgeType::Declared,
        ],
    },
    MapView {
        id: "coverage",
        label: "Coverage",
        nodes: &[NodeType::File, NodeType::Namespace],
        edges: &[],
    },
];

struct MapView {
    id: &'static str,
    label: &'static str,
    nodes: &'static [NodeType],
    edges: &'static [EdgeType],
}

pub fn write(
    plan: &BuildPlan,
    nav: &NavTree,
    api_registry: &ApiRegistry,
    map_js: &str,
    written: &mut Vec<String>,
) -> Result<(), String> {
    let groups = document_groups(nav, &plan.graph);
    let shown = shown_levels(&plan.config, &plan.audience_level);
    let input = Input {
        graph: &plan.graph,
        index: plan.symbol_index.as_ref(),
        pages: plan.page_symbols(),
        shown: &shown,
        groups: &groups,
    };
    let data = depmap::build(&input);
    write_map_plan(plan, nav, api_registry, map_js, &data, written)
}

fn write_map_plan(
    plan: &BuildPlan,
    nav: &NavTree,
    api_registry: &ApiRegistry,
    map_js: &str,
    data: &MapData,
    written: &mut Vec<String>,
) -> Result<(), String> {
    let json = serde_json::to_string(data).map_err(|e| e.to_string())?;
    let body = format!("docatlas.load(\"map\",{json});\n");
    write_asset(&plan.out, "_docatlas/map-data.js", &body, written)?;
    write_asset(&plan.out, "_docatlas/map.js", map_js, written)?;
    let html = render_map_html(plan, nav, api_registry, data)?;
    write_asset(&plan.out, &html_file(MAP_PAGE_ID), &html, written)?;
    Ok(())
}

fn render_map_html(
    plan: &BuildPlan,
    nav: &NavTree,
    api_registry: &ApiRegistry,
    data: &MapData,
) -> Result<String, String> {
    let mut panels = String::new();
    for (i, view) in VIEWS.iter().enumerate() {
        let hidden = if i == 0 { "" } else { " hidden" };
        let body = if view.id == "coverage" {
            coverage_panel(data, api_registry)
        } else {
            let table = edge_table(data, view, api_registry);
            format!(
                "<h2 class=\"da-map-table-title\">{} edges</h2>\
<div class=\"da-map-table-wrap\"><table class=\"da-map-table\">\
<thead><tr><th scope=\"col\">From</th><th scope=\"col\">To</th><th scope=\"col\">Type</th></tr></thead>\
<tbody>{table}</tbody></table></div>",
                escape_html(view.label),
            )
        };
        panels.push_str(&format!(
            "<section class=\"da-map-panel\" data-da-map-view=\"{}\"{hidden}>{body}</section>",
            escape_html(view.id),
        ));
    }
    let view_buttons: String = VIEWS
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                "<button type=\"button\" class=\"da-map-view-btn{}\" data-da-map-view=\"{}\" aria-pressed=\"{}\">{}</button>",
                if i == 0 { " da-map-view-active" } else { "" },
                escape_html(v.id),
                if i == 0 { "true" } else { "false" },
                escape_html(v.label),
            )
        })
        .collect();
    let content = format!(
        r#"<div class="da-map-toolbar">
<label class="da-map-search-label" for="da-map-search">Filter nodes</label>
<input type="search" id="da-map-search" class="da-map-search" autocomplete="off" spellcheck="false" placeholder="Search nodes…" />
<div class="da-map-view-btns" role="toolbar" aria-label="Map view">{view_buttons}</div>
</div>
<div class="da-map-stage" id="da-map-stage" role="application" aria-labelledby="da-map-heading" data-module-prefix="{module_prefix}" data-node-limit="{NODE_LIMIT}">
<div class="da-map-controls">
<button type="button" class="da-map-btn" id="da-map-back" hidden>← All groups</button>
<p class="da-map-status" id="da-map-status" role="status"></p>
<button type="button" class="da-map-btn" id="da-map-zoom-out" aria-label="Zoom out">−</button>
<button type="button" class="da-map-btn" id="da-map-zoom-in" aria-label="Zoom in">+</button>
<button type="button" class="da-map-btn" id="da-map-reset">Reset</button>
</div>
<svg class="da-map-svg" id="da-map-svg" role="group" tabindex="0" aria-label="Dependency graph" aria-describedby="da-map-hint"></svg>
<ul class="da-map-legend" id="da-map-legend" aria-label="Legend"></ul>
<p class="da-map-hint" id="da-map-hint">Drag a node to move it, drag the background to pan, scroll to zoom. Keyboard: Tab goes through the nodes, Enter opens one, arrow keys move it. When the map itself has the focus, arrow keys pan and + and − zoom.</p>
</div>
<div class="da-map-coverage" id="da-map-coverage" hidden></div>
{panels}"#,
        view_buttons = view_buttons,
        module_prefix = escape_html(&module_prefix(api_registry)),
        panels = panels,
    );

    let mut map_slots: BTreeMap<&str, String> = BTreeMap::new();
    map_slots.insert(
        "heading",
        "<h1 id=\"da-map-heading\">Dependency map</h1>".to_string(),
    );
    map_slots.insert("content", content);
    let main = render(plan.templates.get("map.html").unwrap(), &map_slots)?;

    build::base_page(
        plan,
        MAP_PAGE_ID,
        MAP_PAGE_ID,
        "Dependency map",
        &main,
        nav,
        "",
        &plan.title,
        "map",
        "",
        api_registry,
    )
}

fn coverage_panel(data: &MapData, registry: &ApiRegistry) -> String {
    let tiles: Vec<&MapNode> = data
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeType::File | NodeType::Namespace))
        .filter(|n| n.covered.is_some() && n.total.is_some())
        .collect();
    if tiles.is_empty() {
        return "<p class=\"da-map-coverage-empty\">This build has no documentation coverage data. Add a symbol index to see file and namespace tiles.</p>".to_string();
    }
    let table = coverage_table(&tiles, registry);
    format!(
        "<h2 class=\"da-map-table-title\">Documentation coverage</h2>\
<div class=\"da-map-table-wrap\">{table}</div>"
    )
}

fn coverage_table(nodes: &[&MapNode], registry: &ApiRegistry) -> String {
    let mut rows: Vec<_> = nodes
        .iter()
        .map(|n| {
            let covered = n.covered.unwrap_or(0);
            let total = n.total.unwrap_or(1).max(1);
            (total - covered, n)
        })
        .collect();
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.group.cmp(&b.1.group))
            .then_with(|| a.1.title.cmp(&b.1.title))
    });
    let mut html = String::from(
        "<table class=\"da-map-table da-map-coverage-table\"><thead><tr>\
<th scope=\"col\">Name</th><th scope=\"col\">Module</th><th scope=\"col\">Documented</th><th scope=\"col\">Missing</th></tr></thead><tbody>",
    );
    let show = rows.len().min(MAX_TABLE_ROWS);
    for (missing, node) in rows.iter().take(show) {
        let covered = node.covered.unwrap_or(0);
        let total = node.total.unwrap_or(1);
        let href = escape_html(&node_href(node, registry));
        let kind = escape_html(node_kind_label(node.kind));
        html.push_str(&format!(
            "<tr><td><a href=\"{href}\"><span class=\"da-map-kind\">{kind}</span> {}</a></td>\
<td>{}</td><td>{covered} / {total}</td><td>{missing}</td></tr>",
            escape_html(&node.title),
            escape_html(&node.group),
        ));
    }
    if rows.len() > MAX_TABLE_ROWS {
        let rest = rows.len() - MAX_TABLE_ROWS;
        html.push_str(&format!(
            "<tr><td colspan=\"4\" class=\"da-map-more\">… and {rest} more rows</td></tr>",
        ));
    }
    html.push_str("</tbody></table>");
    html
}

fn edge_table(data: &MapData, view: &MapView, registry: &ApiRegistry) -> String {
    let allowed_nodes: BTreeSet<usize> = data
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| view.nodes.contains(&n.kind))
        .map(|(i, _)| i)
        .collect();
    let edges: Vec<&MapEdge> = data
        .edges
        .iter()
        .filter(|e| {
            view.edges.contains(&e.2)
                && allowed_nodes.contains(&(e.0 as usize))
                && allowed_nodes.contains(&(e.1 as usize))
        })
        .collect();
    let mut rows = String::new();
    let show = edges.len().min(MAX_TABLE_ROWS);
    for e in edges.iter().take(show) {
        let from = &data.nodes[e.0 as usize];
        let to = &data.nodes[e.1 as usize];
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            node_cell(from, registry),
            node_cell(to, registry),
            escape_html(edge_type_label(e.2)),
        ));
    }
    if edges.len() > MAX_TABLE_ROWS {
        let rest = edges.len() - MAX_TABLE_ROWS;
        rows.push_str(&format!(
            "<tr><td colspan=\"3\" class=\"da-map-more\">… and {rest} more edges</td></tr>",
        ));
    }
    rows
}

fn node_cell(node: &MapNode, registry: &ApiRegistry) -> String {
    let href = node_href(node, registry);
    let kind = escape_html(node_kind_label(node.kind));
    format!(
        "<a href=\"{}\"><span class=\"da-map-kind\">{}</span> {}</a>",
        escape_html(&href),
        kind,
        escape_html(&node.title),
    )
}

fn node_href(node: &MapNode, registry: &ApiRegistry) -> String {
    match node.kind {
        NodeType::Doc | NodeType::Symbol => page_href(MAP_PAGE_ID, &node.id, None),
        // The sources are not in the site.
        NodeType::File | NodeType::Namespace => {
            page_href(MAP_PAGE_ID, &registry.module_id(&node.group), None)
        }
    }
}

/// What stands before the module name in the address of a module page, for map.js.
fn module_prefix(registry: &ApiRegistry) -> String {
    let file = html_file(&registry.module_id(""));
    let folder = file.strip_suffix(".html").unwrap_or(&file);
    format!("{}{folder}", root_prefix(MAP_PAGE_ID))
}

fn edge_type_label(t: EdgeType) -> &'static str {
    match t {
        EdgeType::Link => "link",
        EdgeType::Mentions => "mentions",
        EdgeType::Import => "import",
        EdgeType::Declared => "declared",
    }
}

pub(crate) fn node_kind_label(t: NodeType) -> &'static str {
    match t {
        NodeType::Doc => "doc",
        NodeType::File => "file",
        NodeType::Namespace => "namespace",
        NodeType::Symbol => "symbol",
    }
}

/// The title of the navigation group of each document: the group that lists it, else the one it
/// heads, else the one with its folder.
fn document_groups(nav: &NavTree, graph: &crate::graph::Graph) -> BTreeMap<String, String> {
    fn add_items(items: &[NavItem], title: &str, entries: &mut BTreeMap<String, String>) {
        for item in items {
            entries
                .entry(item.id.clone())
                .or_insert_with(|| title.to_string());
            add_items(&item.children, title, entries);
        }
    }
    let mut entries = BTreeMap::new();
    for g in &nav.groups {
        add_items(&g.items, &g.title, &mut entries);
    }
    for g in &nav.groups {
        if let Some(head) = &g.head_href {
            entries
                .entry(head.clone())
                .or_insert_with(|| g.title.clone());
        }
    }
    graph
        .nodes
        .iter()
        .filter(|(_, node)| !node.is_api())
        .filter_map(|(id, _)| {
            let title = entries.get(id).or_else(|| folder_group(nav, id))?;
            Some((id.clone(), title.clone()))
        })
        .collect()
}

/// For a document without an entry (`nav: false`): the group with the longest folder around it.
fn folder_group<'a>(nav: &'a NavTree, id: &str) -> Option<&'a String> {
    nav.groups
        .iter()
        .filter(|g| {
            !g.folder.is_empty()
                && id
                    .strip_prefix(g.folder.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
        .max_by_key(|g| g.folder.len())
        .map(|g| &g.title)
}

fn shown_levels(config: &Config, audience_level: &str) -> Vec<String> {
    let levels = &config.audience.levels;
    let pos = levels
        .iter()
        .position(|l| l == audience_level)
        .unwrap_or(levels.len().saturating_sub(1));
    levels[..=pos].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::depmap;
    use crate::graph::Graph;
    use std::path::Path;

    #[test]
    fn coverage_table_lists_fixture_tiles_sorted_by_missing() {
        let data = depmap::fixture();
        let registry = {
            let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
            let graph = Graph::load(&fixtures.join("graph")).unwrap();
            ApiRegistry::build(&graph, BTreeMap::new())
        };
        let rows: Vec<_> = data
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeType::File | NodeType::Namespace))
            .collect();
        assert_eq!(rows.len(), 7);
        let html = coverage_table(&rows, &registry);
        assert!(html.contains("atlas/net/Client.h"));
        assert!(html.contains("4 / 19"));
        assert!(html.contains("15</td>"), "a row with 15 missing");
        let first_row = html
            .split("<tbody>")
            .nth(1)
            .unwrap()
            .split("</tr>")
            .next()
            .unwrap();
        assert!(
            first_row.contains("Client.h") && first_row.contains(">15</td>"),
            "highest missing count first: {first_row}"
        );
    }

    #[test]
    fn documents_table_lists_fixture_link_edges() {
        let data = depmap::fixture();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let graph = Graph::load(&fixtures.join("graph")).unwrap();
        let registry = ApiRegistry::build(&graph, BTreeMap::new());
        let view = &VIEWS[0];
        let html = edge_table(&data, view, &registry);
        assert!(html.contains("Connect to a server"));
        assert!(html.contains("Glossary"));
        assert!(html.contains(">link<"));
        assert!(!html.contains(">mentions<"));
    }

    /// Writes the map page of `data` for the fixture project; gives map.html and map-data.js.
    fn write_page(data: &MapData, registry: &ApiRegistry) -> (String, String) {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let out = std::env::temp_dir().join(format!(
            "docatlas-map-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&out).unwrap();
        let plan = crate::site::fixture_plan(&out);
        let nav = crate::site::nav::build_nav(
            &plan.config,
            &plan.graph,
            &plan.visible,
            registry,
            &plan.title,
        );
        write_map_plan(&plan, &nav, registry, MAP_JS, data, &mut Vec::new()).unwrap();
        let read = |name: &str| std::fs::read_to_string(out.join("_docatlas").join(name)).unwrap();
        let page = (read("map.html"), read("map-data.js"));
        let _ = std::fs::remove_dir_all(&out);
        page
    }

    const MAP_JS: &str = include_str!("../../assets/map.js");

    #[test]
    fn synthetic_thousand_node_page_stays_small_and_uses_groups() {
        let data = depmap::synthetic(1000);
        let (html, js) = write_page(
            &data,
            &ApiRegistry::build(&Graph::default(), BTreeMap::new()),
        );
        let len = html.len();
        assert!(
            len < 300_000,
            "map.html is {len} bytes; group view should keep it under 300 KB"
        );
        // The script shows groups above the limit that the page names.
        let groups: BTreeSet<&str> = data.nodes.iter().map(|n| n.group.as_str()).collect();
        assert!(data.nodes.len() > NODE_LIMIT);
        assert_eq!(groups.len(), 13);
        assert!(groups.iter().all(|g| !g.is_empty()));
        assert!(html.contains("data-node-limit=\"300\""));
        assert!(html.contains("id=\"da-map-back\" hidden"));
        assert!(MAP_JS.contains("getAttribute(\"data-node-limit\")"));
        assert!(MAP_JS.contains("found.length > nodeLimit"));
        assert!(js.contains("\"group\":\"Module011\""));
    }

    fn api_registry_in(folder: &str) -> ApiRegistry {
        let id = format!("{folder}Atlas.Client");
        let mut node = page(&id);
        node.meta.insert("symbol".into(), "Atlas::Client".into());
        node.meta.insert("module".into(), "Net".into());
        let mut graph = Graph::default();
        graph.nodes.insert(id, node);
        ApiRegistry::build(&graph, BTreeMap::new())
    }

    fn page(id: &str) -> crate::graph::Node {
        crate::graph::Node {
            id: id.into(),
            title: id.into(),
            when: String::new(),
            tags: Vec::new(),
            meta: BTreeMap::new(),
            links: Vec::new(),
            lines: Vec::new(),
            sections: Vec::new(),
        }
    }

    #[test]
    fn the_module_link_prefix_follows_the_api_folder() {
        for (folder, want) in [
            ("api/", "../api/_module/"),
            ("", "../_module/"),
            ("ref/my api/", "../ref/my%20api/_module/"),
        ] {
            let registry = api_registry_in(folder);
            let (html, _) = write_page(&depmap::fixture(), &registry);
            assert!(
                html.contains(&format!("data-module-prefix=\"{want}\"")),
                "{folder:?}"
            );
            // The script and the table give the same address.
            assert_eq!(
                format!("{want}Net.html"),
                page_href(MAP_PAGE_ID, &registry.module_id("Net"), None)
            );
        }
        assert!(!MAP_JS.contains("api/"));
    }

    #[test]
    fn documents_get_the_title_of_their_navigation_group() {
        let mut graph = Graph::default();
        for id in ["README", "faq", "guides/a", "guides/deep/b", "loose/c"] {
            graph.nodes.insert(id.into(), page(id));
        }
        let mut hidden = page("guides/hidden");
        hidden.meta.insert("nav".into(), "false".into());
        graph.nodes.insert(hidden.id.clone(), hidden);
        let visible: BTreeSet<String> = graph.nodes.keys().cloned().collect();
        let registry = ApiRegistry::build(&graph, BTreeMap::new());
        let groups = |config: &Config| {
            let nav = crate::site::nav::build_nav(config, &graph, &visible, &registry, "Site");
            document_groups(&nav, &graph)
        };

        // Without [[site.nav]], documents at the root are in the group with the site title.
        let auto = groups(&Config::default());
        assert_eq!(auto["README"], "Site");
        assert_eq!(auto["faq"], "Site");
        assert_eq!(auto["guides/a"], "Guides");

        let group = |title: &str, folder: &str, items: &[&str]| crate::config::NavGroup {
            title: title.into(),
            folder: folder.into(),
            items: items.iter().map(|s| s.to_string()).collect(),
            collapsed: false,
            tab: false,
        };
        let mut config = Config::default();
        config.site.nav = vec![
            group("Start", "", &["faq", "README"]),
            group("How to", "guides", &[]),
        ];
        let named = groups(&config);
        assert_eq!(named["README"], "Start");
        assert_eq!(named["faq"], "Start");
        assert_eq!(named["guides/a"], "How to");
        assert_eq!(named["guides/deep/b"], "How to");
        assert_eq!(named["guides/hidden"], "How to");
        assert_eq!(named.get("loose/c"), None);
    }

    #[test]
    fn map_js_has_no_random() {
        assert!(!MAP_JS.contains("Math.random"));
        assert!(!MAP_JS.contains("fetch"));
        assert!(!MAP_JS.contains("import("));
        assert!(!MAP_JS.contains("type=\"module\""));
    }

    #[test]
    fn each_map_token_is_defined_in_both_themes() {
        let css = include_str!("../../assets/style.css");
        let mut lines = css.lines();
        let (light, dark) = (lines.next().unwrap(), lines.next().unwrap());
        assert!(light.starts_with(":root{color-scheme:light;"));
        assert!(dark.starts_with("@media not print{:root:not([data-theme=\"light\"]){"));
        for part in css.split("var(--map-").skip(1) {
            let name = part.split([')', ',']).next().unwrap();
            if name == "text-scale" || name == "coverage-ratio" {
                continue; // Set by map.js per tile.
            }
            let token = format!("--map-{name}:");
            assert!(dark.contains(&token), "{token} is not in the dark theme");
            assert!(light.contains(&token), "{token} is not in the light theme");
        }
    }
}
