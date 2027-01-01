//! End-to-end run of one project with C++, C#, Lua, a plugin and two audiences
//! (`tests/fixtures/multi`). Each secret name of the fixture contains "Zebra".

#![cfg(all(feature = "lang-cpp", feature = "lang-csharp", feature = "lang-lua"))]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A copy of the fixture, because `generate` writes into the project.
struct Project(PathBuf);

impl Project {
    fn new(python: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "docatlas-multi-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        for (rel, bytes) in files(&repo.join("tests/fixtures/multi")) {
            let to = dir.join(rel);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::write(to, bytes).unwrap();
        }
        // The copy is not below the repository, and `python3` is not the name on every system.
        let config = dir.join("docatlas.toml");
        let text = fs::read_to_string(&config).unwrap();
        let relative = "command = [\"python3\", \"../flow_plugin.py\"";
        assert!(text.contains(relative), "the plugin command changed");
        let repo = repo.to_string_lossy().replace('\\', "/");
        let absolute =
            format!("command = [\"{python}\", \"{repo}/tests/fixtures/multi/flow_plugin.py\"");
        fs::write(config, text.replace(relative, &absolute)).unwrap();
        Project(dir)
    }

    /// Runs docatlas in the project and returns stdout.
    fn run(&self, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_docatlas"))
            .args(args)
            .env_remove("DOCATLAS_ROOT")
            .current_dir(&self.0)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "docatlas {args:?} failed:\n{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        stdout
    }

    /// The data of the map page of a site.
    fn map(&self, site: &str) -> Map {
        let text = self.read(&format!("{site}/_docatlas/map-data.js"));
        let json = text
            .trim()
            .strip_prefix("docatlas.load(\"map\",")
            .and_then(|t| t.strip_suffix(");"))
            .unwrap();
        Map(serde_json::from_str(json).unwrap())
    }

    /// (covered, total) of `docatlas coverage`.
    fn coverage(&self, options: &[&str]) -> (u64, u64) {
        let text = self.run(&[&["coverage"], options].concat());
        let number = |before: &str, after: &str| -> u64 {
            let rest = text
                .split(before)
                .nth(1)
                .unwrap_or_else(|| panic!("{text}"));
            rest.split(after).next().unwrap().trim().parse().unwrap()
        };
        let covered = number("With a comment or a note:", "\n");
        (covered, number(" of ", " symbols"))
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
    }
}

struct Map(serde_json::Value);

impl Map {
    fn id(&self, i: &serde_json::Value) -> &str {
        let i = i.as_u64().unwrap() as usize;
        self.0["nodes"][i]["id"].as_str().unwrap()
    }

    /// "from -> to" of each edge of a type.
    fn edges(&self, kind: &str) -> Vec<String> {
        let edges = self.0["edges"].as_array().unwrap();
        edges
            .iter()
            .filter(|e| e[2] == kind)
            .map(|e| format!("{} -> {}", self.id(&e[0]), self.id(&e[1])))
            .collect()
    }

    /// (id, covered, total) of each file and namespace: the tiles of the coverage view.
    fn tiles(&self) -> Vec<(&str, u64, u64)> {
        let nodes = self.0["nodes"].as_array().unwrap();
        nodes
            .iter()
            .filter(|n| n["type"] == "file" || n["type"] == "namespace")
            .map(|n| {
                let number = |key: &str| n[key].as_u64().unwrap();
                (
                    n["id"].as_str().unwrap(),
                    number("covered"),
                    number("total"),
                )
            })
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file below `root`: relative path with `/` to its bytes.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(rel.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    out
}

fn find_python() -> Option<&'static str> {
    let found = ["python3", "python"].into_iter().find(|name| {
        Command::new(name)
            .args(["-c", "import sys; sys.exit(sys.version_info[0] != 3)"])
            .status()
            .is_ok_and(|s| s.success())
    });
    if found.is_none() {
        assert!(
            std::env::var_os("CI").is_none(),
            "python3 or python is required when CI is set"
        );
        eprintln!("skipping the multi-language test: python3/python not found");
    }
    found
}

/// Names that only the internal site can show. One or more of each kind of gated content.
const SECRETS: [&str; 8] = [
    "ZebraEvictor",      // C++ class with an internal macro
    "ZebraKeyRing",      // ... in a header whose name is secret
    "ZebraAuditor",      // C# class in an internal source
    "ZebraPurge",        // internal C# member by attribute
    "ZebraSwitch",       // Lua file in an override with force
    "ZebraRitual",       // graph in an internal source
    "guides/operations", // guide with `audience: internal`
    "zebra-runbook.svg", // file name that is secret
];

#[test]
fn generate_two_audiences_from_all_languages() {
    let Some(python) = find_python() else {
        return;
    };
    let project = Project::new(python);
    project.run(&["generate"]);

    for page in [
        "api/Demo.Cache",          // C++
        "api/Demo.Tools.Exporter", // C#
        "api/Scripts.door",        // Lua module
        "api/Scripts.level",       // Lua script
        "api/Host",                // Lua `---@meta` stub
        "api/Flow.Alarm",          // plugin
    ] {
        assert!(
            project.0.join(format!("docs/{page}.md")).is_file(),
            "{page}"
        );
        for site in ["public", "internal"] {
            let html = format!("site/{site}/{page}.html");
            assert!(project.0.join(&html).is_file(), "{html}");
        }
    }
    assert!(
        project
            .read("docs/api/Scripts.level.md")
            .contains("onStart"),
        "the script has no symbols"
    );

    let first = files(&project.0);
    project.run(&["generate"]);
    let second = files(&project.0);
    let changed: Vec<&String> = first
        .keys()
        .chain(second.keys())
        .filter(|f| first.get(*f) != second.get(*f))
        .collect();
    assert!(changed.is_empty(), "a second run changed {changed:?}");

    // Exit code 1 on a dangling link.
    let check = project.run(&["check"]);
    assert!(check.contains("0 dangling"), "{check}");
    let guide = project.read("site/public/guides/caching.html");
    assert!(guide.contains("<img src=\"flow.svg\""), "{guide}");
    for page in ["Demo.Cache", "Demo.Tools.Exporter", "Scripts.door"] {
        assert!(
            guide.contains(&format!("href=\"../api/{page}.html")),
            "the guide has no link to {page}"
        );
    }

    for (query, node) in [
        ("Demo::Cache", "api/Demo.Cache"),
        ("Demo.Tools.Exporter", "api/Demo.Tools.Exporter"),
        ("door.open", "api/Scripts.door"),
        ("Flow.Alarm", "api/Flow.Alarm"),
    ] {
        let found = project.run(&["search", query]);
        assert!(
            found.starts_with(&format!("1. {node} ")),
            "{query}: {found}"
        );
    }

    let coverage = project.run(&["coverage"]);
    assert!(coverage.contains("Documentation coverage:"), "{coverage}");

    let internal = files(&project.0.join("site/internal"));
    for secret in SECRETS {
        let shown = internal.iter().any(|(path, bytes)| {
            path.contains(secret) || String::from_utf8_lossy(bytes).contains(secret)
        });
        assert!(shown, "the internal site does not have {secret}");
    }

    check_maps(&project);
    check_related_panels(&project);
    assert_no_leak(&project);
    check_versions(&project);
    // Again, now with two version folders and the version lists below site/public.
    assert_no_leak(&project);
}

/// The dependency map of both sites, with the edges of each language.
fn check_maps(project: &Project) {
    let internal = project.map("site/internal");
    let public = project.map("site/public");
    let mut public_tiles = vec![
        ("file:cpp/public/demo/Cache.h", 3, 3),
        ("file:graphs/public/Alarm.flow", 1, 3),
        ("file:lua/door.lua", 2, 2),
        ("file:lua/engine.lua", 2, 2),
        ("file:lua/level.lua", 1, 2),
        ("ns:csharp:Demo.Tools", 2, 2),
    ];
    assert_eq!(public.tiles(), public_tiles);
    // The internal members of public types count too, and four containers are secret.
    public_tiles[0] = ("file:cpp/public/demo/Cache.h", 5, 5);
    public_tiles[5] = ("ns:csharp:Demo.Tools", 3, 3);
    public_tiles.extend([
        ("file:cpp/public/demo/ZebraKeys.h", 2, 2),
        ("file:graphs/internal/ZebraRitual.flow", 1, 3),
        ("file:lua/ZebraSwitch.lua", 2, 2),
        ("ns:csharp:Demo.Tools.Zebra", 2, 2),
    ]);
    public_tiles.sort();
    assert_eq!(internal.tiles(), public_tiles);

    let sum = |map: &Map| {
        let tiles = map.tiles();
        (
            tiles.iter().map(|t| t.1).sum::<u64>(),
            tiles.iter().map(|t| t.2).sum::<u64>(),
        )
    };
    assert_eq!(sum(&public), project.coverage(&["--audience", "public"]));
    assert_eq!(sum(&internal), project.coverage(&[]));

    assert_eq!(
        internal.edges("import"),
        [
            "file:cpp/public/demo/Cache.h -> file:cpp/public/demo/ZebraKeys.h",
            "file:lua/level.lua -> file:lua/ZebraSwitch.lua",
            "file:lua/level.lua -> file:lua/door.lua",
            "ns:csharp:Demo.Tools -> ns:csharp:Demo.Tools.Zebra",
        ]
    );
    // The `#include` and the `using` of the fixture lead to secret files.
    assert_eq!(
        public.edges("import"),
        ["file:lua/level.lua -> file:lua/door.lua"]
    );
    assert_eq!(
        public.edges("declared"),
        [
            "api/Demo.Cache -> file:cpp/public/demo/Cache.h",
            "api/Demo.Tools.Exporter -> ns:csharp:Demo.Tools",
            "api/Flow.Alarm -> file:graphs/public/Alarm.flow",
            "api/Host -> file:lua/engine.lua",
            "api/Scripts.door -> file:lua/door.lua",
            "api/Scripts.level -> file:lua/level.lua",
        ]
    );
    let ritual = "api/Secret.ZebraRitual -> file:graphs/internal/ZebraRitual.flow";
    assert!(internal.edges("declared").iter().any(|e| e == ritual));

    // Each row of the tables below the map opens a page of the site.
    for site in ["public", "internal"] {
        let html = project.read(&format!("site/{site}/_docatlas/map.html"));
        let tables = html.split("da-map-panel").skip(1);
        let mut links = 0;
        for link in tables.flat_map(|t| t.split("<td><a href=\"../").skip(1)) {
            let href = link.split('"').next().unwrap();
            let file = project.0.join(format!("site/{site}/{href}"));
            assert!(file.is_file(), "{site}: {href}");
            links += 1;
        }
        assert!(links > 20, "{site}: {links}");
    }
}

fn check_related_panels(project: &Project) {
    let panel = |site: &str| {
        let html = project.read(&format!("site/{site}/api/Demo.Cache.html"));
        let panel = html.split("<aside class=\"da-related\"").nth(1).unwrap();
        panel.split("</aside>").next().unwrap().to_string()
    };
    assert!(panel("public").contains("Caching and export"));
    assert!(!panel("public").contains("Operations"));
    assert!(panel("internal").contains("Caching and export"));
    assert!(panel("internal").contains("Operations"));
}

/// `--version` for both outputs: own folders and own lists.
fn check_versions(project: &Project) {
    for version in ["1.9.0", "2.0.0rc1"] {
        project.run(&["build", "--version", version]);
    }
    for site in ["public", "internal"] {
        let list: serde_json::Value =
            serde_json::from_str(&project.read(&format!("site/{site}/versions.json"))).unwrap();
        let want = serde_json::json!({"latest": "1.9.0", "list": ["2.0.0rc1", "1.9.0"]});
        assert_eq!(list, want, "{site}");
        for version in ["1.9.0", "2.0.0rc1"] {
            let map = project.map(&format!("site/{site}/{version}"));
            assert_eq!(map.0, project.map(&format!("site/{site}")).0);
            let secret = format!("site/{site}/{version}/guides/operations.html");
            assert_eq!(project.0.join(secret).is_file(), site == "internal");
        }
    }
}

/// No file name and no file content of the public site, of any type, and in no site a placeholder of
/// the audience gate.
fn assert_no_leak(project: &Project) {
    let public = files(&project.0.join("site/public"));
    for file in ["_docatlas/map-data.js", "_docatlas/map.html"] {
        assert!(public.contains_key(file), "{file}");
    }
    for extension in [".html", ".js", ".json", ".svg"] {
        assert!(public.keys().any(|f| f.ends_with(extension)), "{extension}");
    }
    let leaks: Vec<&String> = public
        .iter()
        .filter(|(path, bytes)| {
            path.to_lowercase().contains("zebra")
                || String::from_utf8_lossy(bytes)
                    .to_lowercase()
                    .contains("zebra")
        })
        .map(|(path, _)| path)
        .collect();
    assert!(
        leaks.is_empty(),
        "the public site names a secret in {leaks:?}"
    );
    assert!(!public.contains_key("guides/operations.html"));
    for (path, bytes) in files(&project.0.join("site")) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(['\u{E000}', '\u{E001}', '\u{E002}']),
            "{path}"
        );
    }
}
