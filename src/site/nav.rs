//! Sidebar navigation tree.

use crate::config::{Config, NavGroup};
use crate::graph::{Graph, Node};
use crate::site::api::{api_entries, api_nav_entries, ApiRegistry};
use crate::site::paths::{html_file, page_href, root_prefix};
use crate::site::template::escape_html;
use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Debug)]
pub struct NavItem {
    pub id: String,
    pub title: String,
    pub children: Vec<NavItem>,
}

#[derive(Clone, Debug)]
pub struct NavTree {
    pub groups: Vec<NavGroupView>,
}

#[derive(Clone, Debug)]
pub struct NavGroupView {
    pub title: String,
    pub tab: bool,
    pub collapsed: bool,
    pub folder: String,
    pub head_href: Option<String>,
    pub items: Vec<NavItem>,
    /// The pages that the configuration names one by one.
    listed: BTreeSet<String>,
    /// The page that a tab or a card of the group opens. The site always has it.
    address: String,
}

impl NavGroupView {
    /// The link of the tab or card on the page `page_id`.
    pub fn href(&self, page_id: &str) -> String {
        if self.head_href.is_some() {
            return page_href(page_id, &self.address, None);
        }
        format!("{}{}", root_prefix(page_id), html_file(&self.address))
    }
}

impl NavTree {
    /// The group of a page: the first that lists it by name, else the first with its folder. The
    /// start page is the head of a group without a folder, but no page of it.
    pub fn group_of(&self, page_id: &str) -> Option<usize> {
        let in_folder = |g: &NavGroupView| {
            !g.folder.is_empty()
                && page_id
                    .strip_prefix(g.folder.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let listed = self.groups.iter().position(|g| g.listed.contains(page_id));
        listed.or_else(|| self.groups.iter().position(in_folder))
    }
}

pub fn build_nav(
    config: &Config,
    graph: &Graph,
    visible: &BTreeSet<String>,
    api_registry: &ApiRegistry,
    site_title: &str,
) -> NavTree {
    let groups = if !config.site.nav.is_empty() {
        config.site.nav.clone()
    } else {
        default_groups(graph, visible, site_title)
    };
    let mut views = Vec::new();
    for g in groups {
        if g.folder.is_empty() && g.items.is_empty() {
            continue;
        }
        let head = folder_head(&g.folder, graph, visible);
        let items = if is_api_group(&g.folder, api_registry) {
            api_nav_entries(api_registry, graph, "")
        } else {
            group_items(&g, graph, visible)
        };
        // A build can leave out all pages of a group. Then nothing may name it. Without a folder,
        // the head is the start page and no page of the group.
        let Some(address) = group_address(&g.folder, head.as_deref(), &items, visible) else {
            continue;
        };
        let mut listed: BTreeSet<String> = g.items.iter().cloned().collect();
        // Without [[site.nav]], this group has all pages at the root.
        if config.site.nav.is_empty() && g.folder.is_empty() {
            listed.insert("index".into());
        }
        views.push(NavGroupView {
            title: g.title.clone(),
            tab: g.tab,
            collapsed: g.collapsed,
            folder: g.folder.clone(),
            head_href: head,
            items,
            listed,
            address,
        });
    }
    NavTree { groups: views }
}

/// The head, else the list of the folder, else the first page. `None` for a group without pages.
fn group_address(
    folder: &str,
    head: Option<&str>,
    items: &[NavItem],
    visible: &BTreeSet<String>,
) -> Option<String> {
    let prefix = format!("{folder}/");
    // Also for pages with `nav: false` or only in subfolders: each folder with a page has a list.
    let has_list = !folder.is_empty() && visible.iter().any(|id| id.starts_with(&prefix));
    let first = items.first().map(|item| item.id.as_str());
    match head {
        Some(head) if first.is_some() || !folder.is_empty() => Some(head.to_string()),
        _ if has_list => Some(format!("{folder}/index")),
        _ => first.map(str::to_string),
    }
}

fn is_api_group(folder: &str, registry: &ApiRegistry) -> bool {
    !registry.is_empty() && folder == registry.folder
}

fn default_groups(graph: &Graph, visible: &BTreeSet<String>, site_title: &str) -> Vec<NavGroup> {
    let mut groups = Vec::new();
    let root_items: Vec<String> = visible
        .iter()
        .filter(|id| !id.contains('/') && id.as_str() != "index")
        .filter(|id| graph.nodes.get(*id).is_some_and(|n| !nav_hidden(n)))
        .cloned()
        .collect();
    if !root_items.is_empty() {
        groups.push(NavGroup {
            title: site_title.to_string(),
            folder: String::new(),
            items: root_items,
            collapsed: false,
            tab: false,
        });
    }
    let mut tops: BTreeSet<String> = BTreeSet::new();
    for id in visible {
        if let Some((top, _)) = id.split_once('/') {
            tops.insert(top.to_string());
        }
    }
    groups.extend(tops.into_iter().map(|folder| NavGroup {
        title: folder_title(&folder),
        folder,
        items: Vec::new(),
        collapsed: false,
        tab: false,
    }));
    groups
}

fn group_items(g: &NavGroup, graph: &Graph, visible: &BTreeSet<String>) -> Vec<NavItem> {
    let skip: HashSet<String> = g.items.iter().cloned().collect();
    let mut items: Vec<NavItem> = g
        .items
        .iter()
        .filter(|id| visible.contains(*id))
        .map(|id| leaf_item(graph, id))
        .collect();
    if !g.folder.is_empty() {
        items.extend(folder_items(&g.folder, graph, visible, &skip));
    }
    items
}

fn folder_title(folder: &str) -> String {
    folder
        .split('-')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().chain(c).collect(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn folder_head(folder: &str, graph: &Graph, visible: &BTreeSet<String>) -> Option<String> {
    if folder.is_empty() {
        return ["README", "index"]
            .into_iter()
            .find(|candidate| visible.contains(*candidate) && graph.nodes.contains_key(*candidate))
            .map(|s| s.to_string());
    }
    [
        format!("{folder}/index"),
        format!("{folder}/README"),
        folder.to_string(),
    ]
    .into_iter()
    .find(|candidate| visible.contains(candidate) && graph.nodes.contains_key(candidate))
}

fn leaf_item(graph: &Graph, id: &str) -> NavItem {
    let n = &graph.nodes[id];
    NavItem {
        id: id.to_string(),
        title: nav_title(n),
        children: Vec::new(),
    }
}

fn nav_title(n: &Node) -> String {
    n.meta
        .get("nav_title")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| n.title.clone())
}

fn nav_hidden(n: &Node) -> bool {
    n.meta.get("nav").map(|v| v == "false").unwrap_or(false)
}

fn folder_items(
    folder: &str,
    graph: &Graph,
    visible: &BTreeSet<String>,
    skip: &HashSet<String>,
) -> Vec<NavItem> {
    let prefix = format!("{folder}/");
    let mut direct: Vec<&Node> = graph
        .nodes
        .values()
        .filter(|n| {
            n.id.starts_with(&prefix)
                && visible.contains(&n.id)
                && !nav_hidden(n)
                && !skip.contains(&n.id)
        })
        .filter(|n| {
            let rest = n.id.strip_prefix(&prefix).unwrap_or(&n.id);
            !rest.contains('/') && rest != "index" && rest != "README"
        })
        .collect();
    direct.sort_by(nav_cmp);
    let mut out: Vec<NavItem> = direct
        .iter()
        .map(|n| NavItem {
            id: n.id.clone(),
            title: nav_title(n),
            children: Vec::new(),
        })
        .collect();

    let mut subfolders: BTreeSet<String> = BTreeSet::new();
    for n in graph.nodes.values() {
        if !n.id.starts_with(&prefix) || !visible.contains(&n.id) || nav_hidden(n) {
            continue;
        }
        let rest = n.id.strip_prefix(&prefix).unwrap_or(&n.id);
        if let Some(top) = rest.split('/').next() {
            if rest.contains('/') {
                subfolders.insert(top.to_string());
            }
        }
    }
    for top in subfolders {
        let sub_prefix = format!("{prefix}{top}/");
        let head_id = format!("{prefix}{top}");
        let link_id = list_link_id(graph, &head_id);
        let title = if graph.nodes.contains_key(&head_id) {
            nav_title(&graph.nodes[&head_id])
        } else {
            folder_title(&top)
        };
        out.push(NavItem {
            id: link_id,
            title,
            children: collect_children(&sub_prefix, graph, visible, skip),
        });
    }
    out
}

fn nav_cmp(a: &&Node, b: &&Node) -> std::cmp::Ordering {
    let ao = a
        .meta
        .get("nav_order")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(9999);
    let bo = b
        .meta
        .get("nav_order")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(9999);
    ao.cmp(&bo)
        .then_with(|| a.title.cmp(&b.title))
        .then_with(|| a.id.cmp(&b.id))
}

fn list_link_id(graph: &Graph, head_id: &str) -> String {
    if graph.nodes.contains_key(head_id) {
        head_id.to_string()
    } else {
        format!("{head_id}/index")
    }
}

fn collect_children(
    prefix: &str,
    graph: &Graph,
    visible: &BTreeSet<String>,
    skip: &HashSet<String>,
) -> Vec<NavItem> {
    let mut ids: Vec<&Node> = graph
        .nodes
        .values()
        .filter(|n| {
            n.id.starts_with(prefix)
                && visible.contains(&n.id)
                && !nav_hidden(n)
                && !skip.contains(&n.id)
                && n.id[prefix.len()..].split('/').count() == 1
        })
        .collect();
    ids.sort_by(nav_cmp);
    ids.iter()
        .map(|n| NavItem {
            id: n.id.clone(),
            title: nav_title(n),
            children: Vec::new(),
        })
        .collect()
}

pub fn render_sidebar(
    tree: &NavTree,
    graph: &Graph,
    current_id: &str,
    page_id: &str,
    section_key: &str,
    api_registry: &ApiRegistry,
) -> String {
    let mut html = String::from("<nav class=\"da-sidebar-nav\" aria-label=\"Documentation\">\n");
    html.push_str("<label class=\"da-sidebar-filter\"><span class=\"da-sr-only\">Filter</span><input type=\"search\" id=\"da-nav-filter\" placeholder=\"Filter\" autocomplete=\"off\"></label>\n");
    for g in &tree.groups {
        let active = current_section(current_id, &g.folder) == section_key
            || (g.folder.is_empty() && section_key.is_empty());
        let open = active;
        html.push_str(&format!(
            "<details class=\"da-nav-group\" data-section=\"{}\" data-collapsed=\"{}\"{}><summary><span class=\"da-nav-group-title\">{}</span></summary>\n<ul class=\"da-nav-list\">\n",
            escape_html(&g.folder),
            if g.collapsed { "true" } else { "false" },
            if open { " open" } else { "" },
            escape_html(&g.title)
        ));
        if let Some(head) = &g.head_href {
            let active = head == current_id;
            let title = graph
                .nodes
                .get(head)
                .map(nav_title)
                .unwrap_or_else(|| g.title.clone());
            html.push_str(&nav_link(page_id, head, &title, active));
        }
        let items = if is_api_group(&g.folder, api_registry) {
            api_nav_entries(api_registry, graph, current_id)
        } else {
            g.items.clone()
        };
        for item in &items {
            render_nav_item(&mut html, page_id, current_id, item, 0);
        }
        html.push_str("</ul></details>\n");
    }
    html.push_str("</nav>\n");
    html
}

fn render_nav_item(
    html: &mut String,
    page_id: &str,
    current_id: &str,
    item: &NavItem,
    _depth: usize,
) {
    let active = item.id == current_id;
    let title = if item.title.is_empty() {
        item.id.clone()
    } else {
        item.title.clone()
    };
    if item.id.contains("_module/") && !item.children.is_empty() {
        let open = active || item.children.iter().any(|c| subtree_has(c, current_id));
        html.push_str(&format!(
            "<li class=\"da-nav-module{}\"><details{}><summary><a href=\"{}\">{}</a></summary><ul class=\"da-nav-nested\">\n",
            if active { " da-nav-item-active" } else { "" },
            if open { " open" } else { "" },
            escape_html(&page_href(page_id, &item.id, None)),
            escape_html(&title)
        ));
        for c in &item.children {
            render_nav_item(html, page_id, current_id, c, _depth + 1);
        }
        html.push_str("</ul></details></li>\n");
        return;
    }
    html.push_str(&nav_link(page_id, &item.id, &title, active));
    for c in &item.children {
        render_nav_item(html, page_id, current_id, c, _depth + 1);
    }
}

fn subtree_has(item: &NavItem, id: &str) -> bool {
    item.id == id || item.children.iter().any(|c| subtree_has(c, id))
}

fn nav_link(page_id: &str, target_id: &str, title: &str, active: bool) -> String {
    let href = page_href(page_id, target_id, None);
    let current = if active { " aria-current=\"page\"" } else { "" };
    format!(
        "<li class=\"da-nav-item{}\"><a href=\"{}\"{}>{}</a></li>\n",
        if active { " da-nav-item-active" } else { "" },
        escape_html(&href),
        current,
        escape_html(title)
    )
}

/// The sidebar of all pages once, for `[site] sidebar = "lazy"`. Addresses are below the site
/// root. An item is `[address, title]`, then its children, then 1 for a module that folds.
pub fn sidebar_data(tree: &NavTree, graph: &Graph, api_registry: &ApiRegistry) -> String {
    fn row_of(item: &NavItem) -> serde_json::Value {
        let title = if item.title.is_empty() {
            &item.id
        } else {
            &item.title
        };
        let mut row = vec![html_file(&item.id).into(), title.as_str().into()];
        if !item.children.is_empty() {
            let children: Vec<_> = item.children.iter().map(row_of).collect();
            row.push(children.into());
            if item.id.contains("_module/") {
                row.push(1.into());
            }
        }
        serde_json::Value::Array(row)
    }
    let groups: Vec<_> = tree
        .groups
        .iter()
        .map(|g| {
            let head = g.head_href.as_ref().map(|head| {
                let title = graph
                    .nodes
                    .get(head)
                    .map(nav_title)
                    .unwrap_or_else(|| g.title.clone());
                [html_file(head), title]
            });
            let items = if is_api_group(&g.folder, api_registry) {
                api_entries(api_registry, graph, |_| true)
            } else {
                g.items.clone()
            };
            serde_json::json!({
                "folder": g.folder,
                "title": g.title,
                "collapsed": g.collapsed,
                "head": head,
                "items": items.iter().map(row_of).collect::<Vec<_>>(),
            })
        })
        .collect();
    format!(
        "window.docatlasSidebar = {};\n",
        serde_json::Value::from(groups)
    )
}

pub fn current_section(node_id: &str, folder: &str) -> String {
    if folder.is_empty() {
        node_id.split('/').next().unwrap_or("").to_string()
    } else if node_id == folder || node_id.starts_with(&format!("{folder}/")) {
        folder.to_string()
    } else {
        node_id.split('/').next().unwrap_or("").to_string()
    }
}

pub fn breadcrumbs_html(
    graph: &Graph,
    page_id: &str,
    current_id: &str,
    site_title: &str,
) -> String {
    let mut parts = vec![format!(
        "<a href=\"{}\">{}</a>",
        escape_html(
            &page_href(page_id, "index", None)
                .replace("index.html", "../index.html")
                .replace("./", "")
        ),
        escape_html(site_title)
    )];
    // Home link to index.html at root
    let home_href = if page_id.contains('/') {
        format!("{}index.html", root_prefix(page_id))
    } else {
        "index.html".to_string()
    };
    parts[0] = format!(
        "<a href=\"{}\">{}</a>",
        escape_html(&home_href),
        escape_html(site_title)
    );

    let segments: Vec<&str> = current_id.split('/').collect();
    for (i, _) in segments.iter().enumerate() {
        let partial: String = segments[..=i].join("/");
        if i + 1 == segments.len() {
            let title = graph
                .nodes
                .get(current_id)
                .map(|n| n.title.as_str())
                .unwrap_or_else(|| segments.last().copied().unwrap_or(current_id));
            parts.push(escape_html(title));
        } else if graph.nodes.contains_key(&partial) {
            let href = page_href(page_id, &partial, None);
            parts.push(format!(
                "<a href=\"{}\">{}</a>",
                escape_html(&href),
                escape_html(&graph.nodes[&partial].title)
            ));
        }
    }
    format!(
        "<nav class=\"da-breadcrumbs\" aria-label=\"Breadcrumb\">{}</nav>",
        parts.join(" <span class=\"da-bc-sep\">/</span> ")
    )
}

pub fn toc_html(sections: &[crate::graph::Section], min_level: usize, max_level: usize) -> String {
    let items: Vec<String> = sections
        .iter()
        .filter(|s| (min_level..=max_level).contains(&s.level) && !s.heading.is_empty())
        .map(|s| {
            let indent = (s.level.saturating_sub(min_level)) as f32 * 0.75;
            format!(
                "<li class=\"da-toc-item\" style=\"padding-left:{indent}rem\"><a href=\"#{}\">{}</a></li>",
                escape_html(&s.slug),
                escape_html(&s.heading)
            )
        })
        .collect();
    if items.is_empty() {
        return String::new();
    }
    format!(
        "<nav class=\"da-toc\" aria-label=\"On this page\"><p class=\"da-toc-title\">On this page</p><ul>{}</ul></nav>",
        items.join("")
    )
}

pub fn prev_next_html(order: &[String], page_id: &str, current_id: &str, graph: &Graph) -> String {
    let pos = order.iter().position(|id| id == current_id);
    let Some(idx) = pos else {
        return String::new();
    };
    let mut html = String::from("<nav class=\"da-prev-next\" aria-label=\"Previous and next\">");
    if idx > 0 {
        let pid = &order[idx - 1];
        if let Some(n) = graph.nodes.get(pid) {
            html.push_str(&format!(
                "<a class=\"da-prev\" href=\"{}\">← {}</a>",
                escape_html(&page_href(page_id, pid, None)),
                escape_html(&n.title)
            ));
        }
    }
    if idx + 1 < order.len() {
        let nid = &order[idx + 1];
        if let Some(n) = graph.nodes.get(nid) {
            html.push_str(&format!(
                "<a class=\"da-next\" href=\"{}\">{} →</a>",
                escape_html(&page_href(page_id, nid, None)),
                escape_html(&n.title)
            ));
        }
    }
    html.push_str("</nav>");
    html
}

pub fn sidebar_order(tree: &NavTree, visible: &BTreeSet<String>) -> Vec<String> {
    let mut order = Vec::new();
    for g in &tree.groups {
        if let Some(h) = &g.head_href {
            if visible.contains(h) {
                order.push(h.clone());
            }
        }
        walk_order(&g.items, &mut order);
    }
    let known: HashSet<String> = order.iter().cloned().collect();
    order.extend(visible.iter().filter(|id| !known.contains(*id)).cloned());
    order
}

fn walk_order(items: &[NavItem], order: &mut Vec<String>) {
    for it in items {
        order.push(it.id.clone());
        walk_order(&it.children, order);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NavGroup;
    use crate::graph::{Graph, Node};
    use crate::site::api::ApiRegistry;
    use std::collections::BTreeMap;

    fn node(id: &str, title: &str, order: Option<i64>) -> Node {
        let mut meta = BTreeMap::new();
        if let Some(o) = order {
            meta.insert("nav_order".into(), o.to_string());
        }
        Node {
            id: id.into(),
            title: title.into(),
            when: String::new(),
            tags: Vec::new(),
            meta,
            links: Vec::new(),
            lines: vec!["# t".into()],
            sections: Vec::new(),
        }
    }

    #[test]
    fn nav_order_before_title_and_items_before_folder_entries() {
        let mut g = Graph::default();
        g.nodes
            .insert("guides/b".into(), node("guides/b", "B", None));
        g.nodes
            .insert("guides/a".into(), node("guides/a", "A", Some(1)));
        g.nodes
            .insert("guides/z".into(), node("guides/z", "Z", None));
        let visible: BTreeSet<_> = g.nodes.keys().cloned().collect();
        let group = NavGroup {
            title: "G".into(),
            folder: "guides".into(),
            items: vec!["guides/z".into()],
            collapsed: true,
            tab: false,
        };
        let items = group_items(&group, &g, &visible);
        assert_eq!(items[0].id, "guides/z");
        assert_eq!(items[1].id, "guides/a");
        assert_eq!(items[2].id, "guides/b");
        let collapsed = true;
        let _ = collapsed;
    }

    #[test]
    fn root_nodes_get_a_site_title_group() {
        let mut g = Graph::default();
        g.nodes
            .insert("README".into(), node("README", "Read", None));
        g.nodes
            .insert("guides/a".into(), node("guides/a", "A", None));
        let visible: BTreeSet<_> = g.nodes.keys().cloned().collect();
        let api = ApiRegistry::build(&g, Default::default());
        let tree = build_nav(
            &crate::config::Config::default(),
            &g,
            &visible,
            &api,
            "Site",
        );
        assert_eq!(tree.groups[0].title, "Site");
        assert_eq!(tree.groups[0].items[0].id, "README");
    }
}
