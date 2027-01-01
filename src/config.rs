//! `docatlas.toml`. The keys are described in docs/design/config.md. Change both together.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "docatlas.toml";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub project: ProjectInfo,
    pub graph: GraphConfig,
    #[serde(rename = "source")]
    pub sources: Vec<Source>,
    pub cpp: Cpp,
    pub csharp: Csharp,
    pub lua: Lua,
    pub audience: Audience,
    pub index: IndexConfig,
    pub pages: Pages,
    pub site: Site,
    pub versions: Versions,
    #[serde(rename = "output")]
    pub outputs: Vec<Output>,
    #[serde(rename = "plugin")]
    pub plugins: Vec<Plugin>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphConfig {
    pub root: String,
    pub api: bool,
}

impl Default for GraphConfig {
    fn default() -> Self {
        GraphConfig {
            root: "docs".into(),
            api: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub language: String,
    /// One path segment can be `{module}`.
    pub root: String,
    #[serde(default)]
    pub module: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// The level of a declaration without a mark. Empty: `[audience] default`.
    #[serde(default)]
    pub audience: String,
    #[serde(default, rename = "override")]
    pub overrides: Vec<SourceOverride>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceOverride {
    #[serde(default)]
    pub modules: Vec<String>,
    #[serde(default)]
    pub headers: Vec<String>,
    /// A text file with one header per line. The override applies to the headers that it does not list.
    #[serde(default)]
    pub headers_not_in: Option<String>,
    pub audience: String,
    /// Also replaces the level of a declaration with a mark.
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cpp {
    pub strip_macros: Vec<String>,
    pub deprecated_macros: Vec<String>,
    pub public_macros: Vec<String>,
    pub exclude_macros: Vec<String>,
    pub exclude_namespaces: Vec<String>,
    pub access: Vec<String>,
    pub max_value_lines: usize,
    pub comment_skip: Vec<String>,
}

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

impl Default for Cpp {
    fn default() -> Self {
        Cpp {
            strip_macros: Vec::new(),
            deprecated_macros: Vec::new(),
            public_macros: list(&["*"]),
            exclude_macros: list(&["_*", "*_H", "*_HPP", "*_H_", "*_INCLUDED"]),
            exclude_namespaces: list(&["*detail"]),
            access: list(&["public", "protected"]),
            max_value_lines: 8,
            comment_skip: list(&[
                "Copyright (c)",
                "SPDX-",
                "NOLINT",
                "clang-format on",
                "clang-format off",
            ]),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Csharp {
    pub access: Vec<String>,
    pub exclude_namespaces: Vec<String>,
    pub comment_skip: Vec<String>,
}

impl Default for Csharp {
    fn default() -> Self {
        Csharp {
            access: list(&["public", "protected"]),
            exclude_namespaces: Vec::new(),
            comment_skip: list(&["Copyright (c)", "SPDX-"]),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lua {
    pub access: Vec<String>,
    pub comment_skip: Vec<String>,
    /// Ordered map from `require` prefix to project-relative folder (longest prefix wins).
    pub require_roots: BTreeMap<String, String>,
}

impl Default for Lua {
    fn default() -> Self {
        Lua {
            access: list(&["public", "protected"]),
            comment_skip: list(&["Copyright (c)", "SPDX-"]),
            require_roots: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audience {
    /// The most public level first.
    pub levels: Vec<String>,
    pub default: String,
    /// The level of a markdown page without `audience:`. Read it with `page_level`.
    #[serde(default = "String::new")]
    pub page_default: String,
    /// Level name to the macros that mark one declaration.
    pub macros: BTreeMap<String, Vec<String>>,
    /// Level name to the macros that stand alone on a line and mark the whole file.
    pub file_macros: BTreeMap<String, Vec<String>>,
    /// Names that `--strict-audience` and its warning do not look for, such as `main`.
    pub strict_ignore: Vec<String>,
}

impl Default for Audience {
    fn default() -> Self {
        Audience {
            levels: list(&["public", "internal"]),
            default: "public".into(),
            // Without an [audience] table nothing is secret. A table without the key gives "".
            page_default: "public".into(),
            strict_ignore: Vec::new(),
            macros: BTreeMap::new(),
            file_macros: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IndexConfig {
    pub out: String,
}

impl Default for IndexConfig {
    fn default() -> Self {
        IndexConfig {
            out: ".docatlas/symbols.json".into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pages {
    /// Below `[graph] root`, so that the pages are nodes.
    pub out: String,
}

impl Default for Pages {
    fn default() -> Self {
        Pages {
            out: "docs/api".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GatedLinks {
    Text,
    Mark,
}

/// `Full` writes the sidebar into each page. `Lazy` writes it once, as a script that draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sidebar {
    Full,
    Lazy,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Site {
    pub out: String,
    pub title: String,
    pub description: String,
    pub logo: String,
    pub favicon: String,
    /// Id of the start page. Empty: `index`, then `README`.
    pub home: String,
    pub base_url: String,
    pub templates: String,
    pub css: Vec<String>,
    pub theme: Theme,
    pub show_review: bool,
    /// What stays of a link to a page that the build leaves out.
    pub gated_links: GatedLinks,
    pub exclude: Vec<String>,
    pub nav: Vec<NavGroup>,
    pub sidebar: Sidebar,
}

impl Default for Site {
    fn default() -> Self {
        Site {
            out: "site".into(),
            title: String::new(),
            description: String::new(),
            logo: String::new(),
            favicon: String::new(),
            home: String::new(),
            base_url: String::new(),
            templates: String::new(),
            css: Vec::new(),
            theme: Theme::default(),
            show_review: true,
            gated_links: GatedLinks::Text,
            exclude: Vec::new(),
            nav: Vec::new(),
            sidebar: Sidebar::Full,
        }
    }
}

/// Token name without `--` to its CSS value.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub dark: BTreeMap<String, String>,
    pub light: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavGroup {
    pub title: String,
    /// A folder of the graph.
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub collapsed: bool,
    /// Shows a tab in the top bar.
    #[serde(default)]
    pub tab: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Versions {
    /// Newest first.
    pub list: Vec<String>,
    /// Empty: the newest release.
    pub latest: String,
}

/// One site build for one audience.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub name: String,
    pub audience: String,
    pub out: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    pub language: String,
    /// Program and arguments. No shell reads it.
    pub command: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

fn default_timeout() -> u64 {
    60
}

impl Audience {
    /// The level of a markdown page without `audience:`: strict when the file has an `[audience]` table.
    pub fn page_level(&self) -> &str {
        match self.page_default.as_str() {
            "" => self.levels.last().map(String::as_str).unwrap_or_default(),
            level => level,
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let config: Config = toml::from_str(text).map_err(|e| format!("{FILE_NAME}: {e}"))?;
        config.validate()?;
        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Config, String> {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        Config::parse(&text)
    }

    fn validate(&self) -> Result<(), String> {
        let levels = &self.audience.levels;
        if levels.is_empty() {
            return Err(format!("{FILE_NAME}: [audience] levels is empty"));
        }
        let named = [&self.audience.default, &self.audience.page_default]
            .into_iter()
            .chain(self.audience.macros.keys())
            .chain(self.audience.file_macros.keys())
            .chain(self.outputs.iter().map(|o| &o.audience))
            .chain(self.sources.iter().map(|s| &s.audience))
            .chain(
                self.sources
                    .iter()
                    .flat_map(|s| s.overrides.iter().map(|o| &o.audience)),
            );
        for level in named {
            if !level.is_empty() && !levels.contains(level) {
                return Err(format!(
                    "{FILE_NAME}: audience \"{level}\" is not in [audience] levels ({})",
                    levels.join(", ")
                ));
            }
        }
        // A build prunes and lists files in its folder, and a nested folder would mix audiences.
        let folder = |o: &Output| {
            let out = o.out.replace('\\', "/").to_lowercase();
            let parts: Vec<String> = out
                .split('/')
                .filter(|p| !p.is_empty() && *p != ".")
                .map(String::from)
                .collect();
            parts
        };
        for (i, a) in self.outputs.iter().enumerate() {
            for b in &self.outputs[i + 1..] {
                let (fa, fb) = (folder(a), folder(b));
                if fa.starts_with(&fb) || fb.starts_with(&fa) {
                    return Err(format!(
                        "{FILE_NAME}: [[output]] \"{}\" and \"{}\" share a folder",
                        a.name, b.name
                    ));
                }
            }
        }
        Ok(())
    }
}

/// A configuration with the folder that its paths are relative to.
pub struct Project {
    pub config: Config,
    pub dir: PathBuf,
    /// None when no file was found and `config` holds the defaults.
    pub file: Option<PathBuf>,
}

/// Loads `explicit`, else the nearest `docatlas.toml` in `start` or above it, else the defaults.
pub fn discover(explicit: Option<&Path>, start: &Path) -> Result<Project, String> {
    let absolute =
        |p: &Path| std::path::absolute(p).map_err(|e| format!("path {}: {e}", p.display()));
    let Some(file) = explicit.map(Path::to_path_buf).or_else(|| find(start)) else {
        return Ok(Project {
            config: Config::default(),
            dir: absolute(start)?,
            file: None,
        });
    };
    let config = Config::load(&file)?;
    let file = absolute(&file)?;
    Ok(Project {
        config,
        dir: file.parent().unwrap_or(&file).to_path_buf(),
        file: Some(file),
    })
}

/// Writes a file only when its content changes, and creates its folder. Returns true for a write.
pub fn write_if_changed(path: &Path, content: &[u8]) -> Result<bool, String> {
    if std::fs::read(path).is_ok_and(|old| old == content) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
    }
    std::fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(true)
}

/// The nearest `docatlas.toml` in `start` or in a folder above it.
pub fn find(start: &Path) -> Option<PathBuf> {
    // `.` has no parent, so a relative path would only look in the folder itself.
    std::path::absolute(start)
        .ok()?
        .ancestors()
        .map(|dir| dir.join(FILE_NAME))
        .find(|file| file.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_gives_the_defaults() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.graph.root, "docs");
        assert!(c.graph.api);
        assert_eq!(c.audience.levels, ["public", "internal"]);
        assert_eq!(c.cpp.max_value_lines, 8);
        assert_eq!(c.csharp.access, ["public", "protected"]);
        assert!(c.csharp.exclude_namespaces.is_empty());
        assert_eq!(c.csharp.comment_skip, ["Copyright (c)", "SPDX-"]);
        assert_eq!(c.lua.access, ["public", "protected"]);
        assert_eq!(c.lua.comment_skip, ["Copyright (c)", "SPDX-"]);
        assert!(c.lua.require_roots.is_empty());
    }

    #[test]
    fn lua_table_and_require_roots_parse_and_reject_unknown_fields() {
        let c = Config::parse(
            "[lua]\naccess = [\"public\", \"protected\", \"private\"]\ncomment_skip = [\"Generated\"]\n\n[lua.require_roots]\n\"/Shared/\" = \"Games/Shared/Content/\"\n\"/Game/\" = \"Games/{module}/Content/\"\n",
        )
        .unwrap();
        assert_eq!(c.lua.access, ["public", "protected", "private"]);
        assert_eq!(c.lua.comment_skip, ["Generated"]);
        assert_eq!(c.lua.require_roots["/Shared/"], "Games/Shared/Content/");
        assert_eq!(c.lua.require_roots["/Game/"], "Games/{module}/Content/");

        assert!(Config::parse("[lua]\nunknown_key = true\n")
            .unwrap_err()
            .contains("unknown_key"));
    }

    #[test]
    fn csharp_table_parses_and_rejects_unknown_fields() {
        let c = Config::parse(
            "[csharp]\naccess = [\"public\", \"internal\"]\nexclude_namespaces = [\"*.Generated\"]\ncomment_skip = [\"Auto-generated\"]\n",
        )
        .unwrap();
        assert_eq!(c.csharp.access, ["public", "internal"]);
        assert_eq!(c.csharp.exclude_namespaces, ["*.Generated"]);
        assert_eq!(c.csharp.comment_skip, ["Auto-generated"]);

        assert!(Config::parse("[csharp]\nunknown_key = true\n")
            .unwrap_err()
            .contains("unknown_key"));
    }

    #[test]
    fn fixture_config_parses() {
        let c = Config::parse(include_str!("../tests/fixtures/docatlas.toml")).unwrap();
        assert_eq!(c.sources[0].root, "source/{module}/include");
        assert_eq!(c.sources[0].overrides[0].audience, "internal");
        assert_eq!(c.audience.macros["public"], ["ATLAS_PUBLIC"]);
        assert_eq!(c.plugins[0].timeout_seconds, 60);
        assert_eq!(c.outputs.len(), 2);
    }

    #[test]
    fn a_page_without_a_level_is_strict_only_with_an_audience_table() {
        assert_eq!(Config::parse("").unwrap().audience.page_level(), "public");
        let c = Config::parse("[audience]\nlevels = [\"sdk\", \"engine\"]\ndefault = \"sdk\"\n");
        assert_eq!(c.unwrap().audience.page_level(), "engine");
    }

    #[test]
    fn the_example_in_the_documentation_parses() {
        let doc = include_str!("../docs/design/config.md").replace("\r\n", "\n");
        let (_, example) = doc.split_once("```toml\n").unwrap();
        let c = Config::parse(example.split("```").next().unwrap()).unwrap();
        assert_eq!(c.audience.levels, ["public", "internal"]);
        assert!(c.sources[0].overrides[1].force);
    }

    #[test]
    fn rejects_an_unknown_key_and_an_unknown_level() {
        assert!(Config::parse("[site]\ntitel = \"x\"\n")
            .unwrap_err()
            .contains("titel"));
        assert!(Config::parse("[audience]\ndefault = \"secret\"\n")
            .unwrap_err()
            .contains("secret"));
    }

    #[test]
    fn rejects_outputs_that_share_a_folder() {
        let toml = |a: &str, b: &str| {
            format!("[[output]]\nname = \"a\"\naudience = \"public\"\nout = \"{a}\"\n[[output]]\nname = \"b\"\naudience = \"internal\"\nout = \"{b}\"\n")
        };
        assert!(Config::parse(&toml("site/a", "site/ab")).is_ok());
        for (a, b) in [("site", "site/"), ("site", "./site/b"), ("x/y", "x")] {
            let e = Config::parse(&toml(a, b)).unwrap_err();
            assert!(e.contains("share a folder"), "{e}");
        }
    }

    #[test]
    fn finds_the_file_from_a_subfolder() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        assert_eq!(
            find(&fixtures.join("graph/guides")),
            Some(fixtures.join(FILE_NAME))
        );
    }
}
