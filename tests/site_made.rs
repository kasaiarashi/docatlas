//! Files that the build makes stay when a page links a file with the same address, and each page has
//! the search filter of its navigation group. Lane `site`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

const LEVELS: &str =
    "[audience]\nlevels = [\"public\", \"internal\"]\ndefault = \"internal\"\npage_default = \"internal\"\n";

/// A project with the files of its graph.
fn project(config: &str, files: &[(&str, &str)]) -> PathBuf {
    let base = std::env::var_os("TEMP").map_or_else(std::env::temp_dir, PathBuf::from);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base.join(format!(
        "docatlas-site-made-{}-{nanos}-{seq}",
        std::process::id()
    ));
    for (path, text) in files {
        let path = dir.join("graph").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let config = format!("[project]\nname = \"Demo\"\n[graph]\nroot = \"graph\"\n{config}");
    fs::write(dir.join("docatlas.toml"), config).unwrap();
    dir
}

/// Builds and returns the warnings.
fn build(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .current_dir(dir)
        .arg("build")
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    stderr
}

/// The files of a site with their paths, "/" between the parts.
fn files(site: &Path) -> Vec<(String, String)> {
    fn walk(site: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(site, &path, out);
            } else {
                let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
                let name = path.strip_prefix(site).unwrap().to_string_lossy();
                out.push((name.replace('\\', "/"), text));
            }
        }
    }
    let mut out = Vec::new();
    walk(site, site, &mut out);
    out.sort();
    out
}

const PUBLIC: &str = "---\naudience: public\n---\n";

/// Addresses that the build makes itself.
const MADE: &[&str] = &[
    "b.html",
    "index.html",
    "404.html",
    "sub/index.html",
    "sitemap.xml",
    ".nojekyll",
    ".docatlas-files.json",
    "_docatlas/style.css",
    "_docatlas/search/meta.js",
    "_docatlas/own.css",
];

/// A project whose start page links `linked`. The files exist only `with_files`.
fn linking(linked: &[String], with_files: bool) -> PathBuf {
    let links: String = linked.iter().map(|f| format!("[x]({f})\n")).collect();
    let start = format!(
        "{PUBLIC}# Start\n\n{links}\n[x](files/a.zip) [x](old/b.html) [x](vault/s.html) [x](vault/index.html)\n"
    );
    let page = format!("{PUBLIC}# Page\n");
    let mut graph = vec![
        ("README.md", start.as_str()),
        ("b.md", &page),
        ("sub/p.md", &page),
        ("vault/s.md", "# Secret\n"),
        ("vault/s.html", "AUTHOR"),
        ("vault/index.html", "AUTHOR"),
        ("files/a.zip", "zip"),
        ("old/b.html", "old"),
    ];
    if with_files {
        graph.extend(linked.iter().map(|f| (f.as_str(), "AUTHOR")));
    }
    let site = "[site]\nbase_url = \"https://example.com/docs/\"\n";
    project(&format!("{LEVELS}{site}"), &graph)
}

#[test]
fn a_linked_file_replaces_no_made_file() {
    let lower: Vec<String> = MADE.iter().map(|f| f.to_string()).collect();
    let upper: Vec<String> = MADE.iter().map(|f| f.to_uppercase()).collect();
    for linked in [lower, upper] {
        for version in [&[][..], &["--version", "1.0.0"]] {
            let args = [&["--audience", "public", "--out", "out"], version].concat();
            let plain = linking(&linked, false);
            build(&plain, &args);
            let dir = linking(&linked, true);
            // The second build finds all files of the first.
            for _ in 0..2 {
                let warnings = build(&dir, &args);
                for file in &linked {
                    let line = format!("warn: linked file not copied: {file}: ");
                    assert_eq!(warnings.matches(&line).count(), 1, "{file}\n{warnings}");
                }
                assert_eq!(warnings.matches("not copied").count(), linked.len());
                assert!(!warnings.contains("vault"), "{warnings}");
                // Each made file is as it is without the files of the author.
                let site = files(&dir.join("out"));
                assert_eq!(site, files(&plain.join("out")));
                assert!(site.iter().all(|(_, text)| text != "AUTHOR"));
                for copied in ["files/a.zip", "old/b.html"] {
                    assert!(site.iter().any(|(name, _)| name.ends_with(copied)));
                }
            }
        }
    }
}

#[test]
fn a_page_left_out_by_the_configuration_gets_no_old_copy() {
    let dir = project(
        "[site]\nexclude = [\"draft/*\"]\n",
        &[
            (
                "a.md",
                "# A\n\n[x](draft/index.html) [x](DRAFT/INDEX.html)\n",
            ),
            ("draft/README.md", "# Draft\n"),
            ("draft/index.html", "AUTHOR"),
        ],
    );
    let warnings = build(&dir, &["--out", "out"]);
    // Where file names have a case, `DRAFT/INDEX.html` names no file and is warned about.
    assert!(!warnings.contains("draft"), "{warnings}");
    let site = files(&dir.join("out"));
    assert!(site.iter().all(|(_, text)| text != "AUTHOR"));
}

#[test]
fn the_logo_can_be_a_linked_file() {
    let page = ("a.md", "# A\n\n![x](img/logo.png)\n");
    let config = "[site]\nlogo = \"img/logo.png\"\n";
    for (linked, warned) in [("LOGO", 0), ("OTHER", 1)] {
        let dir = project(config, &[page, ("img/logo.png", linked)]);
        fs::create_dir_all(dir.join("img")).unwrap();
        fs::write(dir.join("img/logo.png"), "LOGO").unwrap();
        let warnings = build(&dir, &["--out", "out"]);
        assert_eq!(warnings.matches("img/logo.png").count(), warned);
        let logo = fs::read_to_string(dir.join("out/img/logo.png")).unwrap();
        assert_eq!(logo, "LOGO");
    }
}

#[test]
fn a_page_stays_when_the_last_build_had_its_file_in_other_case() {
    let dir = project("", &[("a.md", "# A\n"), ("b.md", "# B\n")]);
    build(&dir, &["--out", "out"]);
    let manifest = dir.join("out/.docatlas-files.json");
    let list = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, list.replace("\"b.html\"", "\"B.HTML\"")).unwrap();
    build(&dir, &["--out", "out"]);
    let page = fs::read_to_string(dir.join("out/b.html")).unwrap();
    assert!(page.contains("<h1"), "{page}");
}

#[test]
fn the_versions_data_stays_in_a_build_without_a_version() {
    let page = "# A\n\n[x](versions.json) [x](1.0.0/a.html)\n";
    let own = [
        ("a.md", page),
        ("versions.json", "AUTHOR"),
        ("1.0.0/a.html", "AUTHOR"),
    ];
    let dir = project("", &own);
    build(&dir, &["--out", "out", "--version", "1.0.0"]);
    let before = fs::read_to_string(dir.join("out/versions.json")).unwrap();
    let warnings = build(&dir, &["--out", "out"]);
    assert_eq!(warnings.matches("not copied").count(), 2, "{warnings}");
    let after = fs::read_to_string(dir.join("out/versions.json")).unwrap();
    assert_eq!(before, after);
    let old = fs::read_to_string(dir.join("out/1.0.0/a.html")).unwrap();
    assert!(old.contains("<h1"), "{old}");

    // Without versions it is a file like others, in each build.
    let dir = project("", &own);
    for _ in 0..2 {
        build(&dir, &["--out", "new"]);
        let copy = fs::read_to_string(dir.join("new/versions.json")).unwrap();
        assert_eq!(copy, "AUTHOR");
    }
}

/// The group titles, and the group number of each page.
fn search_groups(site: &Path) -> (Vec<String>, Vec<(String, i64)>) {
    let meta = fs::read_to_string(site.join("_docatlas/search/meta.js")).unwrap();
    let json = meta
        .strip_prefix("docatlas.load(\"search/meta\",")
        .and_then(|rest| rest.trim_end().strip_suffix(");"))
        .unwrap();
    let meta: serde_json::Value = serde_json::from_str(json).unwrap();
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    let groups = meta["groups"].as_array().unwrap().iter().map(text);
    let pages = meta["pages"].as_array().unwrap().iter();
    (
        groups.collect(),
        pages
            .map(|p| (text(&p[0]), p[2].as_i64().unwrap()))
            .collect(),
    )
}

#[test]
fn a_page_has_the_search_filter_of_its_group() {
    let group = |title: &str, rest: &str| format!("[[site.nav]]\ntitle = \"{title}\"\n{rest}\n");
    let config = [
        group("Gone", "items = [\"nothing\"]"),
        group("Guides", "folder = \"guides\""),
        group("List", "items = [\"list/a\", \"guides/listed\"]"),
        group("Both", "folder = \"both\"\nitems = [\"list/b\"]"),
    ]
    .concat();
    let pages = [
        ("README.md", "# Start\n"),
        ("guides/a.md", "# A\n"),
        ("guides/deep/b.md", "# B\n"),
        ("guides/listed.md", "# Listed\n"),
        ("guides-old/a.md", "# Old\n"),
        ("list/a.md", "# LA\n"),
        ("list/b.md", "# LB\n"),
        ("list/c.md", "# Zanzibar\n"),
        ("both/a.md", "# BA\n"),
    ];
    let dir = project(&config, &pages);
    build(&dir, &["--out", "out"]);
    let (groups, found) = search_groups(&dir.join("out"));
    assert_eq!(groups, ["Guides", "List", "Both"]);
    let want = [
        ("README", -1),
        ("both/a", 2),
        ("guides-old/a", -1),
        ("guides/a", 0),
        ("guides/deep/b", 0),
        ("guides/listed", 1),
        ("list/a", 1),
        ("list/b", 2),
        ("list/c", -1),
    ];
    let want: Vec<_> = want.iter().map(|(p, g)| (p.to_string(), *g)).collect();
    assert_eq!(found, want);
    // "All" does not look at the number: the words of the page are in the index.
    let words = fs::read_to_string(dir.join("out/_docatlas/search/terms/za.js")).unwrap();
    assert!(words.contains("zanzibar"), "{words}");

    // Without [[site.nav]], the group with the title of the site has the pages at the root.
    let dir = project("", &[("index.md", "# I\n"), ("x.md", "# X\n"), pages[1]]);
    build(&dir, &["--out", "out"]);
    let (groups, found) = search_groups(&dir.join("out"));
    assert_eq!(groups, ["Demo", "Guides"]);
    let found: Vec<_> = found.iter().map(|(p, g)| (p.as_str(), *g)).collect();
    assert_eq!(found, [("guides/a", 1), ("index", 0), ("x", 0)]);
}
