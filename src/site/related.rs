//! Related panel at the end of guide and API pages. Contract: docs/design/site.md §Dependency map.

use crate::graph::Graph;
use crate::site::build::BuildPlan;
use crate::site::paths::page_href;
use crate::site::template::escape_html;
use std::collections::BTreeSet;

const MAX_ENTRIES: usize = 20;

/// Plain HTML for the related slot, or empty when there is nothing to show.
pub fn panel_html(plan: &BuildPlan, page_id: &str, shell_id: &str) -> String {
    let graph = &plan.graph;
    let entries = incoming_docs(graph, page_id, &plan.visible);
    if entries.is_empty() {
        return String::new();
    }
    // A guide is any page without a symbol, so no folder name decides the list.
    let title = if graph.nodes.get(page_id).is_some_and(|n| n.is_api()) {
        "Guides that mention it"
    } else {
        "Linked from"
    };
    format!(
        "<aside class=\"da-related\" data-search=\"exclude\">{}</aside>",
        section(title, &entries, shell_id)
    )
}

/// Documents that link to the page, as (id, title), sorted by title without case, then by id.
fn incoming_docs(
    graph: &Graph,
    page_id: &str,
    visible: &BTreeSet<String>,
) -> Vec<(String, String)> {
    let Some(sources) = graph.back.get(page_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for src in sources {
        if !visible.contains(src) {
            continue;
        }
        let Some(node) = graph.nodes.get(src) else {
            continue;
        };
        if node.is_api() {
            continue;
        }
        out.push((src.clone(), node.title.clone()));
    }
    out.sort_by_cached_key(|(id, title)| (title.to_lowercase(), id.clone()));
    out
}

fn section(title: &str, entries: &[(String, String)], shell_id: &str) -> String {
    let show = entries.len().min(MAX_ENTRIES);
    let mut list = String::new();
    for (id, name) in entries.iter().take(show) {
        let href = escape_html(&page_href(shell_id, id, None));
        list.push_str(&format!(
            "<li><a href=\"{href}\">{}</a></li>",
            escape_html(name)
        ));
    }
    let rest = entries.len().saturating_sub(show);
    let more = if rest > 0 {
        format!("<p class=\"da-related-more\">… and {rest} more</p>")
    } else {
        String::new()
    };
    format!(
        "<section class=\"da-related-section\"><h2 class=\"da-related-title\">{}</h2><ul class=\"da-related-list\">{list}</ul>{more}</section>",
        escape_html(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::fixture_plan;
    use std::path::Path;

    fn panel(plan: &BuildPlan, id: &str) -> String {
        panel_html(plan, id, id)
    }

    /// A plan of a small graph of its own: a symbol page and the given documents.
    fn plan_of(docs: &[(&str, &str)]) -> BuildPlan {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "docatlas-related-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |id: &str, text: String| {
            let path = dir.join(format!("{id}.md"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("api/Thing", "---\nsymbol: Thing\n---\n# Thing\n".into());
        for (id, title) in docs {
            write(id, format!("# {title}\n\nSee [[api/Thing]].\n"));
        }
        let mut plan = fixture_plan(Path::new("unused"));
        plan.graph = Graph::load(&dir).unwrap();
        plan.visible = plan.graph.nodes.keys().cloned().collect();
        std::fs::remove_dir_all(&dir).unwrap();
        plan
    }

    #[test]
    fn symbol_lists_all_document_backlinks_in_one_list() {
        let plan = fixture_plan(Path::new("unused"));
        let html = panel(&plan, "api/Atlas.Net.Client");
        assert!(html.contains("Guides that mention it"));
        assert!(html.contains("Connect to a server"));
        assert!(!html.contains("Linked from"));
        assert!(html.contains("Architecture overview"));
        assert!(html.contains("Debug the network"));
    }

    #[test]
    fn guide_shows_inbound_doc_links_only() {
        let plan = fixture_plan(Path::new("unused"));
        let html = panel(&plan, "guides/connect");
        assert!(html.contains("Linked from"));
        assert!(html.contains("Install Atlas"));
        assert!(!html.contains("Guides that mention it"));
    }

    #[test]
    fn page_without_backlinks_has_no_panel() {
        let plan = fixture_plan(Path::new("unused"));
        assert!(panel(&plan, "guides/pack-assets").is_empty());
    }

    #[test]
    fn guides_in_any_folder_are_listed_on_a_symbol_page() {
        let plan = plan_of(&[("howto/use-thing", "Use the thing")]);
        let html = panel(&plan, "api/Thing");
        assert!(html.contains("Guides that mention it"));
        assert!(html.contains("Use the thing"));
    }

    #[test]
    fn titles_sort_without_case_and_then_by_id() {
        let plan = plan_of(&[("a", "beta"), ("c", "Alpha"), ("b", "alpha")]);
        let entries = incoming_docs(&plan.graph, "api/Thing", &plan.visible);
        let ids: Vec<&str> = entries.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }

    #[test]
    fn panel_lists_twenty_entries_and_counts_the_rest() {
        for (count, rest) in [(20, None), (21, Some(1)), (25, Some(5))] {
            let names: Vec<String> = (0..count).map(|i| format!("notes/n{i:02}")).collect();
            let docs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "Note")).collect();
            let html = panel(&plan_of(&docs), "api/Thing");
            assert_eq!(html.matches("<li>").count(), 20, "{count} backlinks");
            match rest {
                Some(rest) => assert!(
                    html.contains(&format!("… and {rest} more</p>")),
                    "{count} backlinks: {html}"
                ),
                None => assert!(!html.contains("da-related-more"), "{html}"),
            }
        }
    }
}
