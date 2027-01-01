//! Orchestrates `docatlas build`.

use crate::config::{self, write_if_changed, Config, Project};
use crate::extract::pattern::match_glob;
use crate::graph::{Graph, Node};
use crate::pages::names::PageSymbols;
use crate::site::api::{
    api_breadcrumbs, api_display_heading, api_filter_titles, base_name, count_pages_with_orphans,
    render_api_overview, render_api_page, render_module_list, ApiRegistry,
};
use crate::site::gate;
use crate::site::lang::{qualified_separator, scopes};
use crate::site::markdown::{node_body_lines, render_body, MdContext};
use crate::site::media::copy_assets;
use crate::site::nav::{
    breadcrumbs_html, build_nav, current_section, prev_next_html, render_sidebar, sidebar_data,
    sidebar_order, toc_html,
};
use crate::site::paths::{html_path, path_key, root_prefix, validate_ids};
use crate::site::redact;
use crate::site::search_index;
use crate::site::template::{escape_html, render};
use crate::site::BuildArgs;
use crate::symbols::{Symbol, SymbolIndex};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const BUILTIN_TEMPLATES: &[(&str, &str)] = &[
    ("base.html", include_str!("../../templates/base.html")),
    ("doc.html", include_str!("../../templates/doc.html")),
    ("list.html", include_str!("../../templates/list.html")),
    ("home.html", include_str!("../../templates/home.html")),
    ("api.html", include_str!("../../templates/api.html")),
    ("map.html", include_str!("../../templates/map.html")),
    ("404.html", include_str!("../../templates/404.html")),
];

const STYLE_CSS: &str = include_str!("../../assets/style.css");
const SITE_JS: &str = include_str!("../../assets/site.js");
const THEME_JS: &str = include_str!("../../assets/theme.js");
const NAV_JS: &str = include_str!("../../assets/nav.js");
const SIDEBAR_JS: &str = include_str!("../../assets/sidebar.js");
const SEARCH_JS: &str = include_str!("../../assets/search.js");
pub(crate) const MAP_JS: &str = include_str!("../../assets/map.js");

/// The files of the last build.
pub(crate) const MANIFEST: &str = ".docatlas-files.json";

pub struct BuildPlan {
    pub graph: Graph,
    pub config: Config,
    pub out: PathBuf,
    pub title: String,
    pub templates: BTreeMap<String, String>,
    /// Ids of all nodes of `graph`.
    pub visible: BTreeSet<String>,
    /// Ids that this build leaves out. No page may name them.
    pub gated: BTreeSet<String>,
    pub audience_level: String,
    pub symbol_index: Option<SymbolIndex>,
    /// Audience badges render only when some page or member is not on the most public level.
    pub show_audience_badges: bool,
    /// The top bar names the audience: the project has more than one output or level in use.
    pub show_audience_label: bool,
    /// Folder of `docatlas.toml`, for paths such as `[site] logo`.
    pub config_dir: PathBuf,
    /// Set when `docatlas build --version` writes under `<site_root>/<name>/`.
    pub version_name: Option<String>,
    page_symbols: PageSymbols,
}

impl BuildPlan {
    pub(crate) fn page_symbols(&self) -> &PageSymbols {
        &self.page_symbols
    }

    /// The symbol of an API page.
    pub fn symbol(&self, page: &Node) -> Option<&Symbol> {
        let index = self.symbol_index.as_ref()?;
        self.page_symbols.of_page(page).map(|i| &index.symbols[i])
    }

    /// True when a base type of `symbol` is a type that this build leaves out.
    pub fn is_gated_base(&self, base: &str, symbol: &Symbol) -> bool {
        let Some(index) = &self.symbol_index else {
            return false;
        };
        let name = base_name(base).split('<').next().unwrap_or_default().trim();
        let levels = &self.config.audience.levels;
        let rank = |level: &str| levels.iter().position(|l| l == level);
        let sep = qualified_separator(&symbol.language);
        scopes(&symbol.qualified_name, &symbol.language)
            .into_iter()
            .map(|scope| format!("{scope}{sep}{name}"))
            .chain([name.to_string()])
            .find_map(|qn| {
                self.page_symbols
                    .named(&qn)
                    .map(|i| &index.symbols[i])
                    .find(|s| s.language == symbol.language)
            })
            .is_some_and(|s| rank(&s.audience) > rank(&self.audience_level))
    }
}

/// One site to write.
pub struct Target {
    pub out: PathBuf,
    pub audience: String,
    pub title: String,
}

/// The sites that the options and the file ask for: every `[[output]]`, or one with `--audience`,
/// `--out` or a file without outputs.
pub fn targets(project: &Project, args: &BuildArgs) -> Result<Vec<Target>, String> {
    let config = &project.config;
    let levels = &config.audience.levels;
    if let Some(level) = &args.audience {
        if !levels.contains(level) {
            return Err(format!(
                "unknown audience level: {level} (levels: {})",
                levels.join(", ")
            ));
        }
    }
    let title = [&config.site.title, &config.project.name]
        .into_iter()
        .find(|t| !t.is_empty())
        .cloned()
        .or_else(|| {
            let folder = project.dir.file_name()?;
            Some(folder.to_string_lossy().to_string())
        })
        .unwrap_or_default();
    let mut found: Vec<Target> = config
        .outputs
        .iter()
        .filter(|o| {
            args.audience
                .as_ref()
                .is_none_or(|level| *level == o.audience)
        })
        .map(|o| Target {
            out: project.dir.join(&o.out),
            audience: o.audience.clone(),
            title: if o.title.is_empty() {
                title.clone()
            } else {
                o.title.clone()
            },
        })
        .collect();
    if args.audience.is_none() && args.out.is_some() {
        found.clear();
    }
    if found.is_empty() {
        let out = match config.site.out.as_str() {
            "" => "site",
            out => out,
        };
        found.push(Target {
            out: project.dir.join(out),
            audience: args
                .audience
                .clone()
                .or_else(|| levels.last().cloned())
                .unwrap_or_default(),
            title,
        });
    }
    if let Some(root) = &args.out_root {
        // The names of the outputs, or `site` without any.
        let names: Vec<String> = config
            .outputs
            .iter()
            .filter(|o| args.audience.as_ref().is_none_or(|l| *l == o.audience))
            .map(|o| o.name.clone())
            .collect();
        for (i, target) in found.iter_mut().enumerate() {
            target.out = root.join(names.get(i).map_or("site", String::as_str));
        }
    }
    if let Some(out) = &args.out {
        found.truncate(1);
        found[0].out = out.clone();
    }
    Ok(found)
}

/// The configuration near the graph folder, else near the current folder.
pub fn load_project(root: Option<&Path>, args: &BuildArgs) -> Result<Project, String> {
    let here = Path::new(".");
    let project = config::discover(args.config.as_deref(), root.unwrap_or(here))?;
    if project.file.is_none() && root.is_some() {
        return config::discover(None, here);
    }
    Ok(project)
}

pub fn prepare(
    project: &Project,
    root: Option<&Path>,
    target: Target,
    args: &BuildArgs,
) -> Result<BuildPlan, String> {
    let config = project.config.clone();
    let graph_root = match root {
        Some(r) => r.to_path_buf(),
        None => project.dir.join(&config.graph.root),
    };
    let mut graph = Graph::load(&graph_root)?;

    let index_path = match &args.index {
        Some(path) => Some(path.clone()),
        None => Some(project.dir.join(&config.index.out)).filter(|p| p.is_file()),
    };
    let symbol_index = index_path
        .map(|p| crate::pages::load_index(&p))
        .transpose()?;
    let page_symbols = symbol_index
        .as_ref()
        .map(PageSymbols::new)
        .unwrap_or_default();

    let excluded: BTreeSet<String> = graph
        .nodes
        .iter()
        .filter(|(id, node)| {
            // A page that `pages --prune` kept for its text is not a part of the site.
            let orphan = node.meta.contains_key("symbol")
                && node.meta.get("orphan").is_some_and(|o| o == "true");
            orphan || config.site.exclude.iter().any(|g| match_glob(g, id))
        })
        .map(|(id, _)| id.clone())
        .collect();
    redact::name_empty_sections(&mut graph);
    // Before anything is removed: the names and sections that no output may keep.
    let before = redact::Before::of(&graph);
    let show_audience_label = config.outputs.len() > 1
        || (config.audience.levels.len() > 1
            && uses_levels(&config, &graph, symbol_index.as_ref()));
    graph.nodes.retain(|id, _| !excluded.contains(id));
    let level = config
        .audience
        .levels
        .iter()
        .position(|l| *l == target.audience)
        .ok_or_else(|| format!("unknown audience level: {}", target.audience))?;
    // The names to look for come from the index. The last level leaves nothing out.
    if args.strict_audience && symbol_index.is_none() && level + 1 < config.audience.levels.len() {
        return Err(format!(
            "--strict-audience: the \"{}\" edition cannot be checked without the symbol index: run `docatlas index` or pass --index",
            target.audience
        ));
    }
    let mut gated = gate::apply(
        &mut graph,
        &config.audience,
        level,
        symbol_index.as_ref(),
        &page_symbols,
    )?;
    gated.extend(excluded);
    graph.link();
    let lines: BTreeMap<String, Vec<String>> = graph
        .nodes
        .iter()
        .map(|(id, node)| (id.clone(), node.lines.clone()))
        .collect();
    let mark = config.site.gated_links == config::GatedLinks::Mark;
    redact::strip_comments(&mut graph);
    redact::apply(&mut graph, &gated, &before, mark, &config.site.base_url);
    let mut names = symbol_index
        .as_ref()
        .map(|index| gated_names(&config, index, level))
        .unwrap_or_default();
    names.retain(|name| !config.audience.strict_ignore.contains(name));
    let named = redact::named(&graph, &lines, &names);
    let kind = if args.strict_audience {
        "error"
    } else {
        "warning"
    };
    for message in &named {
        eprintln!("{kind}: {message}");
    }
    if args.strict_audience && !named.is_empty() {
        return Err(format!(
            "--strict-audience: the text of the \"{}\" edition names left out symbols ({})",
            target.audience,
            named.len()
        ));
    }

    let visible: BTreeSet<String> = graph.nodes.keys().cloned().collect();
    validate_ids(&visible)?;

    let template_dir = args.templates.clone().or_else(|| {
        Some(&config.site.templates)
            .filter(|t| !t.is_empty())
            .map(|t| project.dir.join(t))
    });
    let show_audience_badges = audience_badges_needed(&config, &graph, symbol_index.as_ref());
    let version_name = args.version.clone();
    Ok(BuildPlan {
        graph,
        config,
        out: target.out,
        title: target.title,
        templates: load_templates(template_dir.as_deref())?,
        visible,
        gated,
        audience_level: target.audience,
        symbol_index,
        show_audience_badges,
        show_audience_label,
        config_dir: project.dir.clone(),
        version_name,
        page_symbols,
    })
}

/// True when the file says something about audiences, or a page or symbol has a level other than
/// the most public one. Without both, the two default levels mean nothing to a reader.
fn uses_levels(config: &Config, graph: &Graph, index: Option<&SymbolIndex>) -> bool {
    let default = config::Audience::default();
    let set = &config.audience;
    set.levels != default.levels
        || set.page_default != default.page_default
        || !set.macros.is_empty()
        || !set.file_macros.is_empty()
        || audience_badges_needed(config, graph, index)
}

/// Qualified names of symbols above `level` that no shown symbol shares.
fn gated_names(config: &Config, index: &SymbolIndex, level: usize) -> BTreeSet<String> {
    fn walk<'a>(
        symbol: &'a Symbol,
        levels: &[String],
        level: usize,
        hidden: bool,
        names: &mut [BTreeSet<&'a str>; 2],
    ) {
        let rank = levels.iter().position(|l| *l == symbol.audience);
        let hidden = hidden || rank.is_none_or(|r| r > level);
        names[usize::from(hidden)].insert(&symbol.qualified_name);
        for member in &symbol.members {
            walk(member, levels, level, hidden, names);
        }
    }
    let mut names = [BTreeSet::new(), BTreeSet::new()];
    for symbol in &index.symbols {
        walk(symbol, &config.audience.levels, level, false, &mut names);
    }
    let [shown, hidden] = names;
    hidden.difference(&shown).map(|n| n.to_string()).collect()
}

fn audience_badges_needed(config: &Config, graph: &Graph, index: Option<&SymbolIndex>) -> bool {
    let first = config
        .audience
        .levels
        .first()
        .map(String::as_str)
        .unwrap_or("public");
    if graph
        .nodes
        .values()
        .any(|n| n.meta.get("audience").is_some_and(|a| a.as_str() != first))
    {
        return true;
    }
    index.is_some_and(|idx| {
        idx.symbols
            .iter()
            .flat_map(|s| std::iter::once(&s.audience).chain(s.members.iter().map(|m| &m.audience)))
            .any(|a| a.as_str() != first)
    })
}

fn load_templates(override_dir: Option<&Path>) -> Result<BTreeMap<String, String>, String> {
    let mut map: BTreeMap<String, String> = BUILTIN_TEMPLATES
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if let Some(dir) = override_dir {
        if !dir.is_dir() {
            return Err(format!("no template folder {}", dir.display()));
        }
        for (name, _) in BUILTIN_TEMPLATES {
            let path = dir.join(name);
            if path.is_file() {
                let text = fs::read_to_string(&path)
                    .map_err(|e| format!("read template {}: {e}", path.display()))?;
                map.insert(name.to_string(), text);
            }
        }
    }
    Ok(map)
}

/// What the pages of a site need besides their HTML. Sets, so that a page can be shown twice.
#[derive(Default)]
struct Found {
    warnings: BTreeSet<String>,
    /// Files to copy, as paths below the graph root.
    files: BTreeSet<String>,
}

/// Writes the site. `reported` has the warnings that the user has seen: a page can be shown at two
/// addresses and stand in several sites, but each of its faults is reported once.
pub fn execute(plan: &BuildPlan, reported: &mut BTreeSet<String>) -> Result<Vec<String>, String> {
    fs::create_dir_all(&plan.out).map_err(|e| e.to_string())?;
    let mut written = Vec::new();

    let site_title = plan.title.clone();
    let page_langs = plan
        .graph
        .nodes
        .values()
        .filter_map(|n| Some((n.id.clone(), plan.symbol(n)?.language.clone())))
        .collect();
    let api_registry = ApiRegistry::build(&plan.graph, page_langs);
    let nav = build_nav(
        &plan.config,
        &plan.graph,
        &plan.visible,
        &api_registry,
        &site_title,
    );
    let order = sidebar_order(&nav, &plan.visible);

    write_asset(
        &plan.out,
        "_docatlas/style.css",
        &build_style_css(&plan.config),
        &mut written,
    )?;
    written.extend(copy_branding(plan)?);
    write_nav_data(plan, &api_registry, &mut written)?;
    write_asset(&plan.out, "_docatlas/site.js", SITE_JS, &mut written)?;
    write_asset(&plan.out, "_docatlas/theme.js", THEME_JS, &mut written)?;
    write_asset(&plan.out, "_docatlas/nav.js", NAV_JS, &mut written)?;
    if plan.config.site.sidebar == config::Sidebar::Lazy {
        let data = sidebar_data(&nav, &plan.graph, &api_registry);
        write_asset(&plan.out, "_docatlas/sidebar-data.js", &data, &mut written)?;
        write_asset(&plan.out, "_docatlas/sidebar.js", SIDEBAR_JS, &mut written)?;
    }
    if plan.version_name.is_some() {
        write_asset(
            &plan.out,
            "_docatlas/versions-ui.js",
            super::versions::VERSIONS_UI_JS,
            &mut written,
        )?;
    }
    write_asset(&plan.out, "_docatlas/search.js", SEARCH_JS, &mut written)?;

    super::map::write(plan, &nav, &api_registry, MAP_JS, &mut written)?;

    // Rendering is pure, so the pages can share the processor. The order of `written` stays fixed.
    let ids: Vec<&String> = plan.visible.iter().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let results: Vec<Result<(search_index::PageIds, Found), String>> =
        std::thread::scope(|scope| {
            let workers: Vec<_> = ids
                .chunks(ids.len().div_ceil(threads).max(1))
                .map(|chunk| {
                    let (nav, order, title, registry) = (&nav, &order, &site_title, &api_registry);
                    scope.spawn(move || {
                        let mut page_ids = search_index::PageIds::new();
                        let mut found = Found::default();
                        for id in chunk {
                            let html =
                                render_page(plan, nav, order, id, title, registry, id, &mut found)?;
                            write_if_changed(&plan.out.join(html_path(id)), html.as_bytes())?;
                            page_ids.insert(id.to_string(), ids_of(&html, &plan.graph.nodes[*id]));
                        }
                        Ok((page_ids, found))
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| {
                    w.join()
                        .unwrap_or_else(|_| Err("a page failed to render".into()))
                })
                .collect()
        });
    let mut page_ids = search_index::PageIds::new();
    let mut found = Found::default();
    for result in results {
        let (ids, new) = result?;
        page_ids.extend(ids);
        found.warnings.extend(new.warnings);
        found.files.extend(new.files);
    }
    written.extend(ids.iter().map(|id| html_path(id)));

    // Behind the pages: a result must open an address that its page has.
    let search_idx = search_index::build(plan, &nav, &page_ids);
    let (_, search_paths) =
        search_index::write(&plan.out, &search_idx).map_err(|e| e.to_string())?;
    written.extend(search_paths);

    for folder in all_folder_prefixes(&plan.visible) {
        let list_id = format!("{folder}/index");
        // The API folder gets an overview below.
        if plan.visible.contains(&list_id)
            || (!api_registry.is_empty() && folder == api_registry.folder)
        {
            continue;
        }
        let readme_id = format!("{folder}/README");
        let html = if plan.visible.contains(&readme_id) {
            render_page(
                plan,
                &nav,
                &order,
                &readme_id,
                &site_title,
                &api_registry,
                &list_id,
                &mut found,
            )?
        } else {
            render_folder_list(plan, &nav, &folder, &site_title, &api_registry)?
        };
        write_page(plan, &list_id, &html, &mut written)?;
    }

    write_api_aux_pages(plan, &nav, &site_title, &api_registry, &mut written)?;

    let home_html = render_home(plan, &nav, &site_title, &api_registry, &mut found)?;
    write_page(plan, "index", &home_html, &mut written)?;
    write_page(plan, "404", &render_404(plan, &site_title)?, &mut written)?;
    write_asset(&plan.out, ".nojekyll", "", &mut written)?;
    writeln_sitemap(plan, &mut written)?;
    write_pages_index(plan, &mut written)?;
    // Last: a linked file never takes the place of a file above.
    found
        .warnings
        .extend(copy_assets(plan, &found.files, &mut written)?);

    for warning in found.warnings {
        if !reported.contains(&warning) {
            eprintln!("warn: {warning}");
            reported.insert(warning);
        }
    }
    let orphan_pages = count_pages_with_orphans(plan);
    if orphan_pages > 0 {
        eprintln!("note: {orphan_pages} API pages have orphaned symbols");
    }

    written.sort();
    written.dedup();
    prune_previous(&plan.out, &written)?;
    let manifest = serde_json::to_string(&written).map_err(|e| e.to_string())?;
    write_if_changed(&plan.out.join(MANIFEST), manifest.as_bytes())?;
    written.push(MANIFEST.into());

    Ok(written)
}

/// The slugs of the sections of `node` that are an `id` in its page.
fn ids_of(html: &str, node: &Node) -> BTreeSet<String> {
    let ids: BTreeSet<&str> = html
        .split(" id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    node.sections
        .iter()
        .filter(|s| ids.contains(escape_html(&s.slug).as_str()))
        .map(|s| s.slug.clone())
        .collect()
}

fn write_page(
    plan: &BuildPlan,
    id: &str,
    html: &str,
    written: &mut Vec<String>,
) -> Result<(), String> {
    write_asset(&plan.out, &html_path(id), html, written)
}

pub(crate) fn write_asset(
    out: &Path,
    rel: &str,
    content: &str,
    written: &mut Vec<String>,
) -> Result<(), String> {
    write_if_changed(&out.join(rel), content.as_bytes())?;
    written.push(rel.to_string());
    Ok(())
}

fn prune_previous(out: &Path, current: &[String]) -> Result<(), String> {
    let manifest_path = out.join(MANIFEST);
    if !manifest_path.is_file() {
        return Ok(());
    }
    let text = fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
    let prev: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    let cur: BTreeSet<&str> = current.iter().map(|s| s.as_str()).collect();
    let by_key: BTreeMap<String, &str> = cur.iter().map(|s| (path_key(s), *s)).collect();
    // `B.html` of the last build can be the file `b.html` of this one.
    let is_current = |file: &str| {
        by_key.get(&path_key(file)).is_some_and(|now| {
            let real = |path: &str| out.join(path).canonicalize().ok();
            real(now).is_some_and(|now| Some(now) == real(file))
        })
    };
    for file in prev {
        // Only files below the site: the list could be edited or damaged.
        let inside = Path::new(&file)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if inside && !cur.contains(file.as_str()) {
            let p = out.join(&file);
            if p.is_file() && !is_current(&file) {
                let _ = fs::remove_file(p);
            }
        }
    }
    Ok(())
}

pub(crate) fn all_folder_prefixes(visible: &BTreeSet<String>) -> BTreeSet<String> {
    let mut folders = BTreeSet::new();
    for id in visible {
        let parts: Vec<&str> = id.split('/').collect();
        if parts.len() > 1 {
            for i in 1..parts.len() {
                folders.insert(parts[..i].join("/"));
            }
        }
    }
    folders
}

#[allow(clippy::too_many_arguments)]
fn render_page(
    plan: &BuildPlan,
    nav: &crate::site::nav::NavTree,
    order: &[String],
    id: &str,
    site_title: &str,
    api_registry: &ApiRegistry,
    shell_id: &str,
    found: &mut Found,
) -> Result<String, String> {
    let node = &plan.graph.nodes[id];
    let section = current_section(id, "");
    let is_api = node.is_api();
    let toc;
    let prev_next = prev_next_html(order, id, id, &plan.graph);
    let heading = if is_api {
        escape_html(&api_display_heading(plan, node))
    } else {
        escape_html(&node.title)
    };

    let doc_slots = if is_api {
        let crumbs = api_breadcrumbs(api_registry, &plan.graph, shell_id, id, site_title);
        let api = render_api_page(plan, api_registry, id);
        found.warnings.extend(api.warnings);
        found.files.extend(api.files);
        let mut slots = doc_page_slots(&crumbs, &heading, &api.html, &prev_next);
        // The layout does not show each heading of the page file, and lists no dead link.
        let ids = ids_of(&api.html, node);
        let shown: Vec<_> = node
            .sections
            .iter()
            .filter(|s| ids.contains(&s.slug))
            .cloned()
            .collect();
        toc = api_toc_html(&shown, 2, 4);
        slots.insert("badges", api.badges);
        slots.insert("kind", api.kind);
        slots.insert("meta", api.meta);
        slots.insert(
            "related",
            crate::site::related::panel_html(plan, id, shell_id),
        );
        slots
    } else {
        toc = api_toc_html(&node.sections, 2, 4);
        let body_md = node_body_lines(node);
        let md = render_body(
            &MdContext {
                graph: &plan.graph,
                node_id: id,
                shell_id,
                sections: &node.sections,
                skip_first_h1: true,
                gated: &plan.gated,
            },
            &body_md,
        );
        found.warnings.extend(md.warnings);
        found.files.extend(md.files);
        let crumbs = breadcrumbs_html(&plan.graph, shell_id, id, site_title);
        let mut slots = doc_page_slots(&crumbs, &heading, &md.html, &prev_next);
        slots.insert(
            "related",
            crate::site::related::panel_html(plan, id, shell_id),
        );
        slots
    };

    let doc_html = render(
        plan.templates
            .get(if is_api { "api.html" } else { "doc.html" })
            .ok_or("missing doc template")?,
        &doc_slots,
    )?;
    let class = if is_api { "da-api" } else { "da-doc" };
    let main_slot = format!("<article class=\"{class}\">{doc_html}</article>");
    base_page(
        plan,
        shell_id,
        id,
        &node.title,
        &main_slot,
        nav,
        &section,
        site_title,
        if is_api { "api" } else { "doc" },
        &toc,
        api_registry,
    )
}

fn api_toc_html(sections: &[crate::graph::Section], min_level: usize, max_level: usize) -> String {
    let filtered: Vec<_> = sections
        .iter()
        .filter(|s| s.heading != "Orphaned Symbols" && s.heading != "Member Documentation")
        .cloned()
        .collect();
    toc_html(&filtered, min_level, max_level)
}

fn render_folder_list(
    plan: &BuildPlan,
    nav: &crate::site::nav::NavTree,
    folder: &str,
    site_title: &str,
    api_registry: &ApiRegistry,
) -> Result<String, String> {
    let list_id = format!("{folder}/index");
    let items: Vec<String> = plan
        .visible
        .iter()
        .filter(|id| id.starts_with(&format!("{folder}/")) && *id != &list_id)
        .map(|id| {
            let n = &plan.graph.nodes[id];
            let href = crate::site::paths::page_href(&list_id, id, None);
            format!(
                "<li><a href=\"{}\">{}</a></li>",
                escape_html(&href),
                escape_html(&n.title)
            )
        })
        .collect();
    let content = format!("<ul class=\"da-page-list\">{}</ul>", items.join(""));
    let section = folder.to_string();
    let slots = doc_page_slots(
        &breadcrumbs_html(&plan.graph, &list_id, &list_id, site_title),
        &escape_html(&folder_title(folder)),
        &content,
        "",
    );
    let inner = render(plan.templates.get("list.html").unwrap(), &slots)?;
    let main = format!("<article class=\"da-list\">{inner}</article>");
    base_page(
        plan,
        &list_id,
        &list_id,
        &folder_title(folder),
        &main,
        nav,
        &section,
        site_title,
        "list",
        "",
        api_registry,
    )
}

fn write_api_aux_pages(
    plan: &BuildPlan,
    nav: &crate::site::nav::NavTree,
    site_title: &str,
    api_registry: &ApiRegistry,
    written: &mut Vec<String>,
) -> Result<(), String> {
    if api_registry.is_empty() {
        return Ok(());
    }
    let mut lists = Vec::new();
    let overview = api_registry.overview_id();
    if !plan.visible.contains(&overview) {
        let content = render_api_overview(api_registry);
        lists.push((overview, "API Overview".to_string(), content));
    }
    for module in api_registry.by_module.keys() {
        lists.push((
            api_registry.module_id(module),
            format!("{module} API"),
            render_module_list(plan, api_registry, module),
        ));
    }
    for (id, title, content) in lists {
        let html =
            render_generated_list(plan, nav, &id, &title, &content, site_title, api_registry)?;
        write_page(plan, &id, &html, written)?;
    }
    Ok(())
}

fn render_generated_list(
    plan: &BuildPlan,
    nav: &crate::site::nav::NavTree,
    list_id: &str,
    heading: &str,
    content: &str,
    site_title: &str,
    api_registry: &ApiRegistry,
) -> Result<String, String> {
    let section = current_section(list_id, "");
    let slots = doc_page_slots(
        &breadcrumbs_html(&plan.graph, list_id, list_id, site_title),
        &escape_html(heading),
        content,
        "",
    );
    let inner = render(plan.templates.get("list.html").unwrap(), &slots)?;
    let main = format!("<article class=\"da-list\">{inner}</article>");
    base_page(
        plan,
        list_id,
        list_id,
        heading,
        &main,
        nav,
        &section,
        site_title,
        "list",
        "",
        api_registry,
    )
}

fn folder_title(folder: &str) -> String {
    folder
        .rsplit('/')
        .next()
        .unwrap_or(folder)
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

fn resolve_home_id(plan: &BuildPlan) -> Option<String> {
    if !plan.config.site.home.is_empty() {
        let id = plan.config.site.home.clone();
        return plan.visible.contains(&id).then_some(id);
    }
    for id in ["index", "README"] {
        if plan.visible.contains(id) {
            return Some(id.to_string());
        }
    }
    None
}

fn render_home(
    plan: &BuildPlan,
    nav: &crate::site::nav::NavTree,
    site_title: &str,
    api_registry: &ApiRegistry,
    found: &mut Found,
) -> Result<String, String> {
    if let Some(home_id) = resolve_home_id(plan) {
        return render_page(
            plan,
            nav,
            &sidebar_order(nav, &plan.visible),
            &home_id,
            site_title,
            api_registry,
            "index",
            found,
        );
    }
    let mut cards = String::new();
    for g in &nav.groups {
        let href = g.href("index");
        cards.push_str(&format!(
            "<a class=\"da-card\" href=\"{}\"><h3>{}</h3></a>",
            escape_html(&href),
            escape_html(&g.title)
        ));
    }
    let mut slots: BTreeMap<&str, String> = BTreeMap::new();
    slots.insert("heading", escape_html(site_title));
    slots.insert("description", escape_html(&plan.config.site.description));
    slots.insert("actions", String::new());
    slots.insert("cards", cards);
    let inner = render(plan.templates.get("home.html").unwrap(), &slots)?;
    let main = format!("<div class=\"da-home\">{inner}</div>");
    base_page(
        plan,
        "index",
        "index",
        site_title,
        &main,
        nav,
        "",
        site_title,
        "home",
        "",
        api_registry,
    )
}

pub(crate) fn render_404(plan: &BuildPlan, site_title: &str) -> Result<String, String> {
    let home = if plan.config.site.base_url.is_empty() {
        "index.html".to_string()
    } else {
        plan.config.site.base_url.clone()
    };
    let mut slots: BTreeMap<&str, String> = BTreeMap::new();
    slots.insert("home", escape_html(&home));
    slots.insert("title", format!("Not found | {site_title}"));
    let tpl = plan.templates.get("404.html").unwrap();
    render(tpl, &slots)
}

fn doc_page_slots<'a>(
    breadcrumbs: &str,
    heading: &str,
    content: &str,
    prev_next: &str,
) -> BTreeMap<&'a str, String> {
    let mut slots: BTreeMap<&str, String> = BTreeMap::new();
    slots.insert("breadcrumbs", breadcrumbs.to_string());
    slots.insert("badges", String::new());
    slots.insert("heading", heading.to_string());
    slots.insert("content", content.to_string());
    slots.insert("prev_next", prev_next.to_string());
    slots.insert("kind", String::new());
    slots.insert("meta", String::new());
    slots.insert("related", String::new());
    slots
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn base_page(
    plan: &BuildPlan,
    page_id: &str,
    current_id: &str,
    title: &str,
    main: &str,
    nav: &crate::site::nav::NavTree,
    section: &str,
    site_title: &str,
    body_class: &str,
    toc: &str,
    api_registry: &ApiRegistry,
) -> Result<String, String> {
    let root = root_prefix(page_id);
    let lazy = plan.config.site.sidebar == config::Sidebar::Lazy;
    let sidebar = if lazy {
        sidebar_placeholder(&root_prefix(page_id), current_id, section)
    } else {
        format!(
            "<aside class=\"da-sidebar\">{}</aside>",
            render_sidebar(nav, &plan.graph, current_id, page_id, section, api_registry)
        )
    };
    let desc = escape_html(&plan.config.site.description);
    let page_title = escape_html(&format!("{title} | {site_title}"));
    let section_esc = escape_html(section);
    let tabs = render_tabs(nav, page_id, section);
    let menu_btn = "<button type=\"button\" class=\"da-menu-btn\" id=\"da-menu-btn\" aria-label=\"Toggle navigation\" aria-expanded=\"false\"><svg viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"M3 6h18M3 12h18M3 18h18\"/></svg></button>";
    let search_btn = "<button type=\"button\" class=\"da-search-open\" id=\"da-search-open\" aria-haspopup=\"dialog\">Search <kbd>Ctrl K</kbd></button>";
    let theme_btn =
        "<button type=\"button\" class=\"da-theme-toggle\" id=\"da-theme-toggle\" aria-label=\"Toggle theme\">\
<svg class=\"da-icon-sun\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"12\" r=\"4\"/><path d=\"M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4\"/></svg>\
<svg class=\"da-icon-moon\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"M21 13A9 9 0 1 1 11 3a7 7 0 0 0 10 10z\"/></svg></button>";
    let logo = if plan.config.site.logo.is_empty() {
        String::new()
    } else {
        format!(
            "<img class=\"da-brand-logo\" src=\"{}{}\" alt=\"\">",
            escape_html(&root),
            escape_html(&plan.config.site.logo.replace('\\', "/"))
        )
    };
    let favicon_link = if plan.config.site.favicon.is_empty() {
        String::new()
    } else {
        format!(
            "<link rel=\"icon\" href=\"{}{}\">",
            escape_html(&root),
            escape_html(&plan.config.site.favicon.replace('\\', "/"))
        )
    };
    let map_href = format!("{root}_docatlas/map.html", root = escape_html(&root));
    let map_link = if page_id == super::map::MAP_PAGE_ID {
        format!("<a class=\"da-map-link da-map-link-active\" href=\"{map_href}\">Map</a>")
    } else {
        format!("<a class=\"da-map-link\" href=\"{map_href}\">Map</a>")
    };
    let version_markup = if let Some(ver) = &plan.version_name {
        format!(r#"<span class="da-version" id="da-version-label">{ver}</span>"#)
    } else {
        format!(
            r#"<span class="da-version">{}</span>"#,
            escape_html(&plan.config.project.version)
        )
    };
    let audience_label = if plan.show_audience_label {
        let public = plan.config.audience.levels.first() == Some(&plan.audience_level);
        format!(
            "<span class=\"da-audience da-badge da-badge-{}\">{}</span>",
            if public { "public" } else { "restricted" },
            escape_html(&plan.audience_level)
        )
    } else {
        String::new()
    };
    let topbar = format!(
        "<header class=\"da-topbar\"><div class=\"da-topbar-left\">{menu_btn}<a href=\"{}index.html\" class=\"da-brand\">{logo}<span class=\"da-brand-title\">{}</span></a>{audience_label}{version_markup}</div><div class=\"da-topbar-right\">{tabs}{map_link}{search_btn}{theme_btn}</div></header>",
        escape_html(&root),
        escape_html(site_title),
    );
    let outdated_bar = if plan.version_name.is_some() {
        concat!(
            r#"<div class="da-version-outdated" id="da-version-outdated" hidden>"#,
            "This is not the latest documentation. See <a href=\"#\">latest</a>.</div>"
        )
        .to_string()
    } else {
        String::new()
    };
    let main_html = if outdated_bar.is_empty() {
        main.to_string()
    } else {
        format!("{outdated_bar}{main}")
    };
    let skip = "<a class=\"da-skip-link\" href=\"#da-content\">Skip to content</a>";
    let toc_slot = toc.to_string();
    let mut slots: BTreeMap<&str, String> = BTreeMap::new();
    slots.insert("title", page_title);
    slots.insert("description", desc);
    slots.insert("root", escape_html(&root));
    slots.insert("section", section_esc);
    let mut head = format!(
        "<script src=\"{}_docatlas/theme.js\"></script>\n<link rel=\"stylesheet\" href=\"{}_docatlas/style.css\">",
        escape_html(&root),
        escape_html(&root)
    );
    head.push_str(&favicon_link);
    for css in &plan.config.site.css {
        head.push_str(&format!(
            "\n<link rel=\"stylesheet\" href=\"{}{}\">",
            escape_html(&root),
            escape_html(&css.replace('\\', "/"))
        ));
    }
    if !plan.config.site.base_url.is_empty() {
        let base = plan.config.site.base_url.trim_end_matches('/');
        let file = if page_id == "index" {
            "index.html".to_string()
        } else {
            crate::site::paths::html_file(page_id)
        };
        let canon = match &plan.version_name {
            Some(ver) => format!("{base}/{ver}/{file}"),
            None => format!("{base}/{file}"),
        };
        head.push_str(&format!(
            "\n<link rel=\"canonical\" href=\"{}\">",
            escape_html(&canon)
        ));
    }
    slots.insert("head", head);
    slots.insert("topbar", topbar);
    slots.insert("sidebar", format!("{skip}{sidebar}"));
    slots.insert("main", main_html);
    slots.insert("toc", toc_slot);
    slots.insert("search", search_dialog_markup());
    slots.insert("body_class", format!("da-page da-{}", body_class));
    let mut body_extra = String::new();
    if let Some(ver) = &plan.version_name {
        body_extra.push_str(&format!(
            " data-da-version=\"{}\" data-da-page-id=\"{}\" data-da-page-href=\"{}\"",
            escape_html(ver),
            escape_html(current_id),
            escape_html(&crate::site::paths::html_file(current_id))
        ));
        body_extra.push_str(&format!(" data-da-nav-api=\"nav-api-{ver}\""));
    }
    slots.insert("body_extra", body_extra);
    let mut foot = format!(
        "<script src=\"{}_docatlas/site.js\"></script>\n<script src=\"{}_docatlas/search.js\"></script>\n<script src=\"{}_docatlas/nav.js\"></script>",
        escape_html(&root),
        escape_html(&root),
        escape_html(&root)
    );
    if plan.version_name.is_some() {
        let vhref = super::versions::versions_js_href(page_id);
        foot.push_str(&format!(
            "\n<script src=\"{}\"></script>\n<script src=\"{}_docatlas/versions-ui.js\"></script>",
            escape_html(&vhref),
            escape_html(&root)
        ));
    }
    if page_id == super::map::MAP_PAGE_ID {
        foot.push_str(&format!(
            "\n<script src=\"{}_docatlas/map-data.js\"></script>\n<script src=\"{}_docatlas/map.js\"></script>",
            escape_html(&root),
            escape_html(&root),
        ));
    }
    // The sidebar has to stand before the scripts that work on it.
    if lazy {
        let root = escape_html(&root);
        foot = format!(
            "<script src=\"{root}_docatlas/sidebar-data.js\"></script>\n<script src=\"{root}_docatlas/sidebar.js\"></script>\n{foot}"
        );
    }
    slots.insert("foot", foot);
    render(plan.templates.get("base.html").unwrap(), &slots)
}

/// With `[site] sidebar = "lazy"` a page says only where it is; `sidebar.js` draws the list.
fn sidebar_placeholder(root: &str, current_id: &str, section: &str) -> String {
    let root = escape_html(root);
    format!(
        "<aside class=\"da-sidebar\" data-root=\"{root}\" data-current=\"{}\" data-section=\"{}\"><noscript><a href=\"{root}index.html\">Contents</a></noscript></aside>",
        escape_html(&crate::site::paths::html_file(current_id)),
        escape_html(section),
    )
}

pub(crate) fn render_tabs(nav: &crate::site::nav::NavTree, page_id: &str, section: &str) -> String {
    let mut html = String::from("<nav class=\"da-tabs\" aria-label=\"Sections\">");
    for g in &nav.groups {
        if !g.tab {
            continue;
        }
        let active = g.folder == section || current_section(page_id, &g.folder) == section;
        let href = g.href(page_id);
        html.push_str(&format!(
            "<a class=\"da-tab{}\" href=\"{}\">{}</a>",
            if active { " da-tab-active" } else { "" },
            escape_html(&href),
            escape_html(&g.title)
        ));
    }
    html.push_str("</nav>");
    html
}

/// The built-in styles with the tokens of `[site.theme]`. A printed page has the light theme.
fn build_style_css(config: &Config) -> String {
    let rule = |selector: &str, tokens: &BTreeMap<String, String>| {
        let tokens: String = tokens
            .iter()
            .map(|(k, v)| format!("  --{k}: {v};\n"))
            .collect();
        format!("{selector} {{\n{tokens}}}\n")
    };
    let mut css = STYLE_CSS.to_string();
    let theme = &config.site.theme;
    if !theme.light.is_empty() {
        let screen = rule(":root[data-theme=\"light\"]", &theme.light);
        let print = rule(":root:root", &theme.light);
        css.push_str(&format!("\n{screen}@media print {{\n{print}}}\n"));
    }
    if !theme.dark.is_empty() {
        let dark = rule(":root[data-theme=\"dark\"]", &theme.dark);
        css.push_str(&format!("\n@media not print {{\n{dark}}}\n"));
    }
    css
}

fn copy_branding(plan: &BuildPlan) -> Result<Vec<String>, String> {
    let mut written = Vec::new();
    for (key, rel) in [
        ("logo", &plan.config.site.logo),
        ("favicon", &plan.config.site.favicon),
    ] {
        if rel.is_empty() {
            continue;
        }
        let src = plan
            .config_dir
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !src.is_file() {
            return Err(format!("{key} file not found: {}", src.display()));
        }
        let dest = plan
            .out
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = fs::read(&src).map_err(|e| e.to_string())?;
        write_if_changed(&dest, &bytes)?;
        written.push(rel.clone());
    }
    for rel in &plan.config.site.css {
        let src = plan
            .config_dir
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !src.is_file() {
            return Err(format!("css file not found: {}", src.display()));
        }
        let dest = plan
            .out
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = fs::read(&src).map_err(|e| e.to_string())?;
        write_if_changed(&dest, &bytes)?;
        written.push(rel.clone());
    }
    Ok(written)
}

fn write_nav_data(
    plan: &BuildPlan,
    registry: &ApiRegistry,
    written: &mut Vec<String>,
) -> Result<(), String> {
    if registry.is_empty() {
        return Ok(());
    }
    let entries: Vec<_> = api_filter_titles(registry, &plan.graph)
        .into_iter()
        .map(|(title, id)| {
            serde_json::json!({
                "title": title,
                "href": crate::site::paths::html_file(&id),
            })
        })
        .collect();
    let cache_name = match &plan.version_name {
        Some(v) => format!("nav-api-{v}"),
        None => "nav-api".to_string(),
    };
    let body = format!(
        "docatlas.load({:?}, {});",
        cache_name,
        serde_json::to_string(&entries).map_err(|e| e.to_string())?
    );
    write_asset(&plan.out, "_docatlas/nav-data.js", &body, written)
}

fn write_pages_index(plan: &BuildPlan, written: &mut Vec<String>) -> Result<(), String> {
    let Some(ver) = &plan.version_name else {
        return Ok(());
    };
    let home = resolve_home_id(plan).unwrap_or_else(|| "index".to_string());
    let ids: Vec<&str> = plan.visible.iter().map(|s| s.as_str()).collect();
    let payload = serde_json::json!({ "home": home, "ids": ids });
    let body = format!(
        "docatlas.load(\"pages-{ver}\", {});",
        serde_json::to_string(&payload).map_err(|e| e.to_string())?
    );
    write_asset(&plan.out, "_docatlas/pages.js", &body, written)
}

fn writeln_sitemap(plan: &BuildPlan, written: &mut Vec<String>) -> Result<(), String> {
    if plan.config.site.base_url.is_empty() {
        return Ok(());
    }
    let base = plan.config.site.base_url.trim_end_matches('/');
    let prefix = plan
        .version_name
        .as_ref()
        .map(|v| format!("{v}/"))
        .unwrap_or_default();
    let mut urls = String::new();
    for id in &plan.visible {
        let loc = format!("{base}/{prefix}{}", crate::site::paths::html_file(id));
        urls.push_str(&format!("<url><loc>{}</loc></url>\n", escape_html(&loc)));
    }
    urls.push_str(&format!(
        "<url><loc>{}</loc></url>\n",
        escape_html(&format!("{base}/{prefix}index.html"))
    ));
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n"
    );
    write_asset(&plan.out, "sitemap.xml", &xml, written)
}

pub(crate) fn search_dialog_markup() -> String {
    r#"<div class="da-search-backdrop" id="da-search-backdrop" hidden></div>
<div class="da-search-dlg" id="da-search-dlg" role="dialog" aria-modal="true" aria-labelledby="da-search-label" aria-hidden="true" hidden>
<p class="da-sr-only" id="da-search-label">Search documentation</p>
<noscript><p class="da-search-noscript">Search needs JavaScript. Use the sidebar filter or browse the site map.</p></noscript>
<div class="da-search-panel">
<div class="da-search-header">
<input type="search" id="da-search-input" placeholder="Search…" autocomplete="off" spellcheck="false" />
</div>
<div class="da-search-filters" id="da-search-filters" role="toolbar" aria-label="Filter by section"></div>
<div class="da-search-results" id="da-search-results" role="listbox"></div>
<p class="da-search-hint" id="da-search-hint">Type to search. <kbd>/</kbd> or <kbd>Ctrl K</kbd> opens search.</p>
</div>
</div>"#.to_string()
}
