//! Site builder integration tests. Lane `site`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn temp_site() -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|_| std::env::var_os("TEMP").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join(format!(
        "docatlas-site-test-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_build(out: &Path) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let status = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args([
            "build",
            "--config",
            &fixtures.join("docatlas.toml").to_string_lossy(),
            "--root",
            &fixtures.join("graph").to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .status()
        .unwrap();
    assert!(status.success(), "docatlas build failed");
}

/// The callouts without the picture in front of their title.
fn without_icons(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find("<svg class=\"da-callout-icon\"") {
        out.push_str(&rest[..at]);
        rest = rest[at..].split_once("</svg>").unwrap().1;
    }
    out + rest
}

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

#[test]
fn api_signature_cross_links_resolve() {
    let out = temp_site();
    run_build(&out);
    let html = fs::read_to_string(out.join("api/Atlas.Net.Client.html")).unwrap();
    assert!(
        html.contains("Atlas.Net.Endpoint.html"),
        "signature should link Endpoint"
    );
    let connect = fs::read_to_string(out.join("guides/connect.html")).unwrap();
    assert!(
        connect.contains("Atlas.Net.Client.html#"),
        "guide should link to member anchor on Client page"
    );
}

#[test]
fn search_index_present_and_compact() {
    let out = temp_site();
    run_build(&out);
    let meta = fs::read_to_string(out.join("_docatlas/search/meta.js")).unwrap();
    assert!(meta.contains("\"sections\":91"));
    assert!(meta.contains("docatlas.load"));
    let mut total = 0u64;
    walk_search_js(&out.join("_docatlas/search"), &mut total);
    assert!(
        total < 200_000,
        "fixture search payload {total} bytes should stay well under 1 MB"
    );
}

fn walk_search_js(dir: &Path, total: &mut u64) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            walk_search_js(&p, total);
        } else if p.extension().and_then(|e| e.to_str()) == Some("js") {
            *total += fs::metadata(&p).unwrap().len();
        }
    }
}

#[test]
fn related_panel_on_symbol_and_public_build_omits_gated() {
    let out = temp_site();
    run_build(&out);
    let client = fs::read_to_string(out.join("api/Atlas.Net.Client.html")).unwrap();
    assert!(client.contains("da-related"));
    assert!(client.contains("Guides that mention it"));
    assert!(client.contains("Connect to a server"));
    let connect = fs::read_to_string(out.join("guides/connect.html")).unwrap();
    assert!(connect.contains("Linked from"));
    let empty = fs::read_to_string(out.join("guides/pack-assets.html")).unwrap();
    assert!(!empty.contains("da-related"));

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let public = temp_site();
    assert!(Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args(["build", "--audience", "public", "--config"])
        .arg(fixtures.join("docatlas.toml"))
        .arg("--root")
        .arg(fixtures.join("graph"))
        .arg("--out")
        .arg(&public)
        .status()
        .unwrap()
        .success());
    let pub_client = fs::read_to_string(public.join("api/Atlas.Net.Client.html")).unwrap();
    assert!(
        client.contains("Debug the network"),
        "internal build names it"
    );
    assert!(pub_client.contains("da-related"), "public panel must exist");
    assert!(!pub_client.contains("Debug the network"));
}

#[test]
fn coverage_view_lists_fixture_files_on_map_page() {
    let out = temp_site();
    run_build(&out);
    let map = fs::read_to_string(out.join("_docatlas/map.html")).unwrap();
    assert!(map.contains("data-da-map-view=\"coverage\""));
    assert!(map.contains("atlas/net/Client.h"));
    assert!(map.contains("atlas/net/Client.h"));
    assert!(map.contains("Documented"));
    let data = fs::read_to_string(out.join("_docatlas/map-data.js")).unwrap();
    let json = data
        .trim()
        .strip_prefix("docatlas.load(\"map\",")
        .and_then(|d| d.strip_suffix(");"))
        .expect("map-data.js wrapper");
    let json: serde_json::Value = serde_json::from_str(json).unwrap();
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    let mut tiles: Vec<(String, String, u64, u64)> = json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "file" || n["type"] == "namespace")
        .map(|n| {
            (
                text(&n["title"]),
                text(&n["group"]),
                n["covered"].as_u64().unwrap(),
                n["total"].as_u64().unwrap(),
            )
        })
        .collect();
    // Most missing first, then module and name: the order of the table.
    tiles.sort_by_key(|t| (std::cmp::Reverse(t.3 - t.2), t.1.clone(), t.0.clone()));

    let table = map
        .split("da-map-coverage-table")
        .nth(1)
        .and_then(|t| t.split("<tbody>").nth(1))
        .and_then(|t| t.split("</tbody>").next())
        .expect("coverage table");
    let rows: Vec<(String, String, u64, u64)> = table
        .split("</tr>")
        .filter(|row| !row.is_empty())
        .map(|row| {
            let cells: Vec<&str> = row.split("<td>").skip(1).collect();
            let cell = |i: usize| cells[i].split("</td>").next().unwrap();
            let name = cell(0).split("</span> ").nth(1).unwrap();
            let (covered, total) = cell(2).split_once(" / ").unwrap();
            let covered: u64 = covered.parse().unwrap();
            let total: u64 = total.parse().unwrap();
            assert_eq!(cell(3), (total - covered).to_string(), "missing in {row}");
            (
                name.trim_end_matches("</a>").to_string(),
                cell(1).to_string(),
                covered,
                total,
            )
        })
        .collect();
    assert_eq!(rows, tiles, "table and map-data.js list the same tiles");

    let mut values: Vec<(&str, u64, u64)> = rows
        .iter()
        .map(|r| (r.0.rsplit('/').next().unwrap(), r.2, r.3))
        .collect();
    values.sort_unstable();
    assert_eq!(
        values,
        [
            ("Assert.h", 6, 8),
            ("Client.h", 10, 19),
            ("Packet.h", 2, 11),
            ("Result.h", 7, 13),
            ("Vector.h", 7, 14),
            ("packer.py", 2, 2),
        ]
    );
}

#[test]
fn golden_pages_match_fixture() {
    let out = temp_site();
    run_build(&out);
    let golden_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site");
    for name in [
        "index.html",
        "guides/connect.html",
        "guides/install.html",
        "architecture/overview.html",
        "reference/error-codes.html",
        "api/Atlas.Net.Client.html",
        "api/Atlas.ErrorCode.html",
        "api/Atlas.Math.Lerp.html",
    ] {
        let got = norm(&fs::read_to_string(out.join(name)).unwrap_or_else(|e| {
            panic!("missing built page {name}: {e}");
        }));
        let want_path = golden_dir.join(name);
        let want = norm(&fs::read_to_string(&want_path).unwrap_or_else(|e| {
            panic!("missing golden {name}: {e}");
        }));
        assert_eq!(got, want, "page {name} differs from golden");
    }
}

#[test]
fn every_internal_link_resolves() {
    let out = temp_site();
    run_build(&out);
    let mut html_files = Vec::new();
    collect_html(&out, &mut html_files);
    for file in html_files {
        let text = fs::read_to_string(&file).unwrap();
        let base = file.parent().unwrap();
        for href in extract_hrefs(&text) {
            if href.starts_with('#') || href.contains("://") || href == "/" {
                continue;
            }
            let (path, anchor) = href
                .split_once('#')
                .map(|(p, a)| (p, Some(a)))
                .unwrap_or((href.as_str(), None));
            if path.is_empty() || path == "#" {
                continue;
            }
            let target = base.join(path);
            assert!(
                target.is_file(),
                "broken link in {}: {href}",
                file.strip_prefix(&out).unwrap().display()
            );
            if let Some(a) = anchor {
                let page = fs::read_to_string(&target).unwrap();
                assert!(
                    page.contains(&format!("id=\"{a}\"")) || page.contains(&format!("id='{a}'")),
                    "missing anchor #{a} in {path} (linked from {})",
                    file.display()
                );
            }
        }
    }
}

#[test]
fn a_public_build_names_no_gated_symbol() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let out = temp_site();
    let run = |config: &Path| {
        Command::new(env!("CARGO_BIN_EXE_docatlas"))
            .env_remove("DOCATLAS_ROOT")
            .args(["build", "--audience", "public", "--config"])
            .arg(config)
            .arg("--root")
            .arg(fixtures.join("graph"))
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap()
    };
    // Without the symbol index nobody knows the level of a member.
    let bare = out.join("docatlas.toml");
    let toml = fs::read_to_string(fixtures.join("docatlas.toml")).unwrap();
    fs::write(&bare, toml).unwrap();
    let failed = run(&bare);
    assert_eq!(failed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failed.stderr).contains("symbol index"));

    let built = run(&fixtures.join("docatlas.toml"));
    assert!(built.status.success(), "{built:?}");
    let secrets = [
        "PacketHeader",
        "InjectLoss",
        "Corrupt",
        "debug-network",
        "glossary",
        "double Lerp(",
        "Lerp(double",
    ];
    let mut pages = 0;
    let mut dirs = vec![out.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                dirs.push(p);
                continue;
            }
            pages += 1;
            // Take the tags out: the highlighter splits a signature.
            let raw = fs::read_to_string(&p).unwrap();
            let mut text = String::new();
            for part in raw.split('<') {
                text.push_str(part.split_once('>').map_or(part, |(_, t)| t));
            }
            for word in secrets {
                assert!(
                    p == bare || !(raw.contains(word) || text.contains(word)),
                    "{} names {word}",
                    p.display()
                );
            }
        }
    }
    assert!(pages > 50);
    // The slug of the overload that stays is the same as in the full build.
    let full = temp_site();
    run_build(&full);
    let anchors = |site: &Path| {
        let html = fs::read_to_string(site.join("api/Atlas.Math.Lerp.html")).unwrap();
        html.split("<a id=\"")
            .skip(1)
            .map(|p| p.split('"').next().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let (public, all) = (anchors(&out), anchors(&full));
    assert!(public.len() < all.len());
    assert!(public.iter().all(|a| all.contains(a)));
}

#[test]
fn two_builds_are_identical() {
    let a = temp_site();
    let b = temp_site().with_extension("b");
    let _ = fs::remove_dir_all(&b);
    run_build(&a);
    run_build(&b);
    let mut files = Vec::new();
    collect_html(&a, &mut files);
    for f in files {
        let rel = f.strip_prefix(&a).unwrap().to_path_buf();
        let bytes_a = fs::read(&f).unwrap();
        let bytes_b = fs::read(b.join(&rel)).unwrap();
        assert_eq!(
            sha256(&bytes_a),
            sha256(&bytes_b),
            "file {:?} differs between builds",
            rel
        );
    }
}

#[test]
fn output_has_no_fetch_or_es_modules() {
    let out = temp_site();
    run_build(&out);
    let forbidden = ["fetch(", "type=\"module\"", "import("];
    walk(&out, &out, &forbidden);
}

fn walk(dir: &Path, root: &Path, forbidden: &[&str]) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            walk(&p, root, forbidden);
            continue;
        }
        if p.extension().and_then(|e| e.to_str()) != Some("html")
            && p.extension().and_then(|e| e.to_str()) != Some("js")
        {
            continue;
        }
        let text = fs::read_to_string(&p).unwrap();
        for word in forbidden {
            assert!(
                !text.contains(word),
                "{} contains forbidden {:?}",
                p.strip_prefix(root).unwrap().display(),
                word
            );
        }
        let rel = p
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("_docatlas/search/") && rel.ends_with(".js") {
            assert!(
                text.contains("docatlas.load"),
                "{rel} should use docatlas.load"
            );
        }
    }
}

fn collect_html(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            collect_html(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("html") {
            out.push(p);
        }
    }
}

fn extract_hrefs(html: &str) -> Vec<String> {
    let mut hrefs = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("href=\"") {
        let after = &rest[i + 6..];
        if let Some(end) = after.find('"') {
            hrefs.push(after[..end].to_string());
            rest = &after[end..];
        } else {
            break;
        }
    }
    hrefs
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(bytes);
    format!("{h:x}")
}

#[test]
fn site_config_theme_css_and_sitemap() {
    let base = temp_site();
    let graph = base.join("graph");
    fs::create_dir_all(&graph).unwrap();
    fs::write(graph.join("index.md"), "---\ntitle: Home\n---\n\n# Home\n").unwrap();
    fs::write(
        base.join("docatlas.toml"),
        "[site]\ntitle = \"T\"\nbase_url = \"https://example.test/docs\"\n\n[site.theme.dark]\naccent-primary = \"#112233\"\n\n[[site.nav]]\ntitle = \"Main\"\nitems = [\"index\"]\n",
    )
    .unwrap();
    let out = temp_site();
    let status = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "build",
            "--config",
            &base.join("docatlas.toml").to_string_lossy(),
            "--root",
            &graph.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let css = fs::read_to_string(out.join("_docatlas/style.css")).unwrap();
    assert!(css.contains("--accent-primary: #112233"));
    let index = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("rel=\"canonical\" href=\"https://example.test/docs/index.html\""));
    let map = fs::read_to_string(out.join("sitemap.xml")).unwrap();
    assert!(map.contains("<loc>https://example.test/docs/index.html</loc>"));
}

#[test]
fn home_uses_readme_when_no_site_home() {
    let out = temp_site();
    run_build(&out);
    let index = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("made-up networking"));
    assert!(index.contains("da-doc"));
}

#[test]
fn copies_a_linked_image_below_graph_root() {
    let base = temp_site();
    let graph = base.join("graph");
    let img_dir = graph.join("assets");
    fs::create_dir_all(&img_dir).unwrap();
    fs::write(img_dir.join("icon.png"), [0x89, 0x50, 0x4e, 0x47]).unwrap();
    fs::write(
        graph.join("page.md"),
        "---\ntitle: P\nid: page\n---\n\n# P\n\n![x](assets/icon.png)\n",
    )
    .unwrap();
    fs::write(
        base.join("docatlas.toml"),
        r#"
[[site.nav]]
title = "P"
items = ["page"]
"#,
    )
    .unwrap();
    let out = temp_site();
    assert!(Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "build",
            "--config",
            &base.join("docatlas.toml").to_string_lossy(),
            "--root",
            &graph.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .status()
        .unwrap()
        .success());
    assert!(out.join("assets/icon.png").is_file());
    let html = fs::read_to_string(out.join("page.html")).unwrap();
    assert!(html.contains("<img src=\"assets/icon.png\""), "{html}");
}

#[test]
fn nav_data_lists_api_symbols_for_sidebar_filter() {
    let out = temp_site();
    run_build(&out);
    let js = fs::read_to_string(out.join("_docatlas/nav-data.js")).unwrap();
    assert!(js.contains("docatlas.load(\"nav-api\""));
    assert!(js.contains("Atlas::Net::Client"));
    run_build(&out);
}

#[test]
fn hidden_elements_stay_hidden_and_the_theme_button_has_an_icon() {
    let out = temp_site();
    run_build(&out);
    // Without this rule, `display: flex` of the search dialog covers every page.
    let css = fs::read_to_string(out.join("_docatlas/style.css")).unwrap();
    assert!(css.contains("[hidden]{display:none!important}"));
    for page in [
        "index.html",
        "api/Atlas.Net.Client.html",
        "_docatlas/map.html",
    ] {
        let html = fs::read_to_string(out.join(page)).unwrap();
        let button = html.split("id=\"da-theme-toggle\"").nth(1).unwrap();
        let button = button.split("</button>").next().unwrap();
        for icon in ["da-icon-sun", "da-icon-moon"] {
            assert!(button.contains(icon), "{page}: no {icon}");
            assert!(css.contains(icon));
        }
    }
}

#[test]
fn dependency_map_files_exist_and_are_safe() {
    let out = temp_site();
    run_build(&out);
    for rel in [
        "_docatlas/map.html",
        "_docatlas/map-data.js",
        "_docatlas/map.js",
    ] {
        assert!(out.join(rel).is_file(), "missing {rel} in build output");
    }
    let map_html = fs::read_to_string(out.join("_docatlas/map.html")).unwrap();
    let map_js = fs::read_to_string(out.join("_docatlas/map.js")).unwrap();
    let data_js = fs::read_to_string(out.join("_docatlas/map-data.js")).unwrap();
    for text in [&map_html, &map_js, &data_js] {
        assert!(!text.contains("fetch("));
        assert!(!text.contains("type=\"module\""));
        assert!(!text.contains("Math.random"));
    }
    assert!(data_js.contains("docatlas.load(\"map\""));
    assert!(map_html.contains(">link<"));
    assert!(map_html.contains("Connect to a server"));
}

#[test]
fn public_map_data_has_no_gated_node_ids() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let out = temp_site();
    assert!(Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args(["build", "--audience", "public", "--config"])
        .arg(fixtures.join("docatlas.toml"))
        .arg("--root")
        .arg(fixtures.join("graph"))
        .arg("--out")
        .arg(&out)
        .status()
        .unwrap()
        .success());
    let data = fs::read_to_string(out.join("_docatlas/map-data.js")).unwrap();
    for secret in [
        "guides/debug-network",
        "api/Atlas.Net.PacketHeader",
        "reference/glossary",
        "architecture/systems/protocol",
    ] {
        assert!(
            !data.contains(secret),
            "public map-data must not name gated id {secret}"
        );
    }
}

#[test]
fn map_without_symbol_index_lists_documents_only() {
    let base = temp_site();
    let graph = base.join("graph");
    fs::create_dir_all(&graph).unwrap();
    fs::write(
        graph.join("index.md"),
        "---\ntitle: Home\nid: index\n---\n\n# Home\n",
    )
    .unwrap();
    fs::write(
        graph.join("other.md"),
        "---\ntitle: Other\nid: other\n---\n\nLink to [[index]].\n",
    )
    .unwrap();
    fs::write(
        base.join("docatlas.toml"),
        r#"
[audience]
levels = ["public", "internal"]

[[site.nav]]
title = "Main"
items = ["index", "other"]
"#,
    )
    .unwrap();
    let out = temp_site();
    assert!(Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "build",
            "--audience",
            "internal",
            "--config",
            &base.join("docatlas.toml").to_string_lossy(),
            "--root",
            &graph.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .status()
        .unwrap()
        .success());
    let data = fs::read_to_string(out.join("_docatlas/map-data.js")).unwrap();
    assert!(!data.contains("\"file\":"));
    assert!(!data.contains("\"namespace\":"));
    assert!(!data.contains("\"symbol\":"));
    assert!(data.contains("\"doc\""));
}

#[test]
fn two_map_data_builds_match() {
    let a = temp_site();
    let b = temp_site().with_extension("mapb");
    let _ = fs::remove_dir_all(&b);
    run_build(&a);
    run_build(&b);
    let da = fs::read(a.join("_docatlas/map-data.js")).unwrap();
    let db = fs::read(b.join("_docatlas/map-data.js")).unwrap();
    assert_eq!(sha256(&da), sha256(&db));
}

#[test]
fn outside_root_file_link_becomes_code() {
    let base = temp_site();
    let graph = base.join("graph");
    fs::create_dir_all(&graph).unwrap();
    fs::write(
        graph.join("page.md"),
        "---\ntitle: P\nid: page\n---\n\n[secret](../../../outside.zip)\n",
    )
    .unwrap();
    fs::write(
        base.join("docatlas.toml"),
        "[[site.nav]]\ntitle=\"P\"\nitems=[\"page\"]\n",
    )
    .unwrap();
    let out = temp_site();
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "build",
            "--config",
            &base.join("docatlas.toml").to_string_lossy(),
            "--root",
            &graph.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .status()
        .unwrap();
    let html = fs::read_to_string(out.join("page.html")).unwrap();
    assert!(html.contains("<code>../../../outside.zip</code>"));
}

fn run_build_version(out: &Path, version: &str) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let status = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args([
            "build",
            "--config",
            &fixtures.join("docatlas.toml").to_string_lossy(),
            "--root",
            &fixtures.join("graph").to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
            "--version",
            version,
        ])
        .status()
        .unwrap();
    assert!(
        status.success(),
        "docatlas build --version {version} failed"
    );
}

fn snapshot_dir(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    if dir.is_dir() {
        walk(dir, dir, &mut out);
    }
    out
}

#[test]
fn versioned_builds_keep_older_bytes_and_refresh_root() {
    let site = temp_site();
    run_build_version(&site, "1.1.0");
    let snap = snapshot_dir(&site.join("1.1.0"));
    assert!(site.join("versions.json").is_file());
    assert!(site.join("versions.js").is_file());
    let redirect = fs::read_to_string(site.join("index.html")).unwrap();
    assert!(redirect.contains("1.1.0/index.html"));
    assert!(site.join("1.1.0/index.html").is_file());

    run_build_version(&site, "1.2.0");
    let after: BTreeMap<_, _> = snapshot_dir(&site.join("1.1.0"));
    assert_eq!(snap, after, "1.1.0 folder changed after building 1.2.0");
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(site.join("versions.json")).unwrap()).unwrap();
    assert_eq!(manifest["latest"], "1.2.0");
    assert!(manifest["list"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "1.1.0"));
    let redirect2 = fs::read_to_string(site.join("index.html")).unwrap();
    assert!(redirect2.contains("1.2.0/index.html"));
    assert!(site.join("1.2.0/index.html").is_file());
}

#[test]
fn version_list_union_keeps_folder_when_config_list_shrinks() {
    let site = temp_site();
    run_build_version(&site, "1.1.0");
    run_build_version(&site, "1.2.0");
    let base = temp_site();
    fs::write(
        base.join("docatlas.toml"),
        r#"[project]
name = "A"
[graph]
root = "graph"
[site]
out = "site"
[versions]
list = ["1.1.0"]
"#,
    )
    .unwrap();
    fs::create_dir_all(base.join("graph")).unwrap();
    fs::write(base.join("graph/index.md"), "# Home\n").unwrap();
    let out = base.join("site");
    fs::create_dir_all(&out).unwrap();
    fs::copy(site.join("versions.json"), out.join("versions.json")).unwrap();
    fs::create_dir_all(out.join("1.1.0")).unwrap();
    fs::create_dir_all(out.join("1.2.0")).unwrap();
    fs::write(out.join("1.1.0/.keep"), "").unwrap();
    fs::write(out.join("1.2.0/.keep"), "").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "build",
            "--config",
            &base.join("docatlas.toml").to_string_lossy(),
            "--root",
            &base.join("graph").to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
            "--version",
            "1.1.0",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("versions.json")).unwrap()).unwrap();
    assert!(manifest["list"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "1.2.0"));
    assert_eq!(manifest["latest"], "1.2.0");
}

#[test]
fn invalid_version_name_fails_without_writing_site() {
    let site = temp_site();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let status = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "build",
            "--config",
            &fixtures.join("docatlas.toml").to_string_lossy(),
            "--root",
            &fixtures.join("graph").to_string_lossy(),
            "--out",
            &site.to_string_lossy(),
            "--version",
            "..",
        ])
        .status()
        .unwrap();
    assert!(!status.success());
    assert!(!site.join("versions.json").exists());
    assert!(
        fs::read_dir(&site).map(|d| d.count()).unwrap_or(0) == 0,
        "output folder should stay empty"
    );
}

/// A project with a small graph in a fresh folder; `extra` goes to its docatlas.toml.
fn small_project(extra: &str) -> PathBuf {
    let base = temp_site();
    fs::create_dir_all(base.join("graph")).unwrap();
    fs::write(base.join("graph/index.md"), "# Home\n").unwrap();
    fs::write(
        base.join("docatlas.toml"),
        format!("[project]\nname = \"Small\"\n[graph]\nroot = \"graph\"\n{extra}"),
    )
    .unwrap();
    base
}

fn build_in(base: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .current_dir(base)
        .arg("build")
        .args(args)
        .output()
        .unwrap()
}

fn manifest(site: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(site.join("versions.json")).unwrap()).unwrap()
}

fn assert_redirect_exists(site: &Path, latest: &str) {
    assert_eq!(manifest(site)["latest"], latest);
    let redirect = fs::read_to_string(site.join("index.html")).unwrap();
    assert!(redirect.contains(&format!("url={latest}/index.html")));
    assert!(site.join(latest).join("index.html").is_file());
}

#[test]
fn redirect_target_exists_after_a_deleted_version_folder() {
    let base = small_project("");
    for version in ["1.0.0", "2.0.0"] {
        assert!(build_in(&base, &["--version", version]).status.success());
    }
    let site = base.join("site");
    fs::remove_dir_all(site.join("2.0.0")).unwrap();
    assert!(build_in(&base, &["--version", "1.0.0"]).status.success());
    assert_redirect_exists(&site, "1.0.0");
}

#[test]
fn configured_latest_without_a_folder_is_ignored() {
    let base = small_project("[versions]\nlist = [\"2.0.0\"]\nlatest = \"2.0.0\"\n");
    assert!(build_in(&base, &["--version", "1.0.0"]).status.success());
    assert_redirect_exists(&base.join("site"), "1.0.0");
}

#[test]
fn configured_latest_holds_back_a_preview_release() {
    let base = small_project("[versions]\nlatest = \"1.0.0\"\n");
    for version in ["1.0.0", "2.0.0"] {
        assert!(build_in(&base, &["--version", version]).status.success());
    }
    assert_redirect_exists(&base.join("site"), "1.0.0");
}

#[test]
fn damaged_versions_json_stops_the_build_and_changes_no_file() {
    let base = small_project("");
    assert!(build_in(&base, &["--version", "1.0.0"]).status.success());
    let site = base.join("site");
    fs::write(site.join("versions.json"), "{ damaged").unwrap();
    let before = snapshot_dir(&site);
    let out = build_in(&base, &["--version", "2.0.0"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("versions.json"));
    assert_eq!(before, snapshot_dir(&site));
}

#[test]
fn reserved_version_names_write_nothing() {
    let base = small_project("");
    for name in [
        "index.html",
        "VERSIONS.json",
        "versions.js",
        ".nojekyll",
        "_docatlas",
        "404.html",
        ".hidden",
    ] {
        let out = build_in(&base, &["--version", name]);
        assert!(!out.status.success(), "{name} was accepted");
        assert!(!base.join("site").exists(), "{name} wrote files");
    }
}

#[test]
fn versioned_root_has_nojekyll_and_404_and_a_plain_build_warns() {
    let base = small_project("");
    assert!(build_in(&base, &["--version", "1.0.0"]).status.success());
    let site = base.join("site");
    assert_eq!(fs::read(site.join(".nojekyll")).unwrap(), b"");
    let not_found = fs::read_to_string(site.join("404.html")).unwrap();
    assert!(not_found.contains("Page not found"));
    let plain = build_in(&base, &[]);
    assert!(plain.status.success());
    assert!(String::from_utf8_lossy(&plain.stderr).contains("warning:"));
}

#[test]
fn two_outputs_keep_separate_version_lists() {
    let base = small_project(
        "[audience]\nlevels = [\"public\", \"internal\"]\n\
         [[output]]\nname = \"public\"\naudience = \"public\"\nout = \"pub\"\n\
         [[output]]\nname = \"internal\"\naudience = \"internal\"\nout = \"int\"\n",
    );
    // A symbol index is needed for a build that gates.
    let index = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/symbols.json");
    let index = index.to_string_lossy();
    let out = build_in(&base, &["--index", &index, "--version", "1.0.0"]);
    assert!(out.status.success());
    let out = build_in(
        &base,
        &[
            "--index",
            &index,
            "--version",
            "2.0.0",
            "--audience",
            "public",
        ],
    );
    assert!(out.status.success());
    let public = manifest(&base.join("pub"));
    let internal = manifest(&base.join("int"));
    assert_eq!(public["list"], serde_json::json!(["2.0.0", "1.0.0"]));
    assert_eq!(public["latest"], "2.0.0");
    assert_eq!(internal["list"], serde_json::json!(["1.0.0"]));
    assert_eq!(internal["latest"], "1.0.0");
}

#[test]
fn versioned_pages_reach_the_root_versions_js() {
    let site = temp_site();
    run_build_version(&site, "1.0.0");
    let target = site.join("versions.js").canonicalize().unwrap();
    for page in ["index.html", "guides/connect.html", "_docatlas/map.html"] {
        let path = site.join("1.0.0").join(page);
        let html = fs::read_to_string(&path).unwrap();
        let src = html
            .split("src=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .find(|src| src.ends_with("versions.js"))
            .unwrap_or_else(|| panic!("{page} loads no versions.js"));
        let found = path.parent().unwrap().join(src).canonicalize();
        assert_eq!(found.ok(), Some(target.clone()), "{page}: {src}");
        assert!(html.contains("data-da-version=\"1.0.0\""));
        assert!(html.contains("<span class=\"da-version\" id=\"da-version-label\">1.0.0</span>"));
        assert!(!html.contains("<select"));
    }
}

/// Each file below `dir` with its text.
fn all_files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(all_files(&path));
        } else {
            let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
            out.push((path, text));
        }
    }
    out
}

#[test]
fn a_gated_link_in_a_callout_is_in_no_file_of_the_public_build() {
    let base = small_project(
        "[audience]\nlevels = [\"public\", \"internal\"]\npage_default = \"public\"\n",
    );
    fs::write(
        base.join("graph/secret.md"),
        "---\naudience: internal\n---\n# Hidden page\n",
    )
    .unwrap();
    fs::write(
        base.join("graph/open.md"),
        "# Open\n\n> [!NOTE] See [the zebra](secret.md)\n> Ask [the zebra][z] or\n> [a longer\n> zebra](secret.md) <a href=\"secret.md\">here</a>.\n\n[z]: secret.md\n\n## More\n\n> A plain quote with [the zebra](secret.md).\n",
    )
    .unwrap();
    let built = build_in(&base, &["--audience", "public", "--out", "out"]);
    assert!(built.status.success(), "{built:?}");
    let files = all_files(&base.join("out"));
    assert!(files.iter().any(|(_, text)| text.contains("the zebra")));
    for (path, text) in files {
        assert!(!text.contains("secret"), "{} names it", path.display());
    }
}

#[test]
fn a_callout_in_the_notes_of_an_api_page_renders() {
    let base = small_project("");
    fs::create_dir_all(base.join("graph/api")).unwrap();
    fs::write(
        base.join("graph/api/Thing.md"),
        "---\nsymbol: Thing\nkind: class\n---\n# Thing\n\n<!-- BEGIN HUMAN: Thing -->\n> [!TIP] Use it\n> Read [the start](../index.md) **first**.\n\n| Key | Value |\n|---|---|\n| `replication.limit` | zeppelin |\n<!-- END HUMAN: Thing -->\n",
    )
    .unwrap();
    let built = build_in(&base, &["--out", "out"]);
    assert!(built.status.success(), "{built:?}");
    let html = fs::read_to_string(base.join("out/api/Thing.html")).unwrap();
    assert!(
        without_icons(&html).contains("<p class=\"da-callout-title\">Use it</p>\n<p>Read <a href=\"../index.html\">the start</a> <strong>first</strong>.</p>\n</blockquote>"),
        "{html}"
    );
    assert!(
        html.contains("<div class=\"da-table-wrap\" role=\"region\" aria-label=\"Table\" tabindex=\"0\">\n<table>"),
        "{html}"
    );
    let found = all_files(&base.join("out"))
        .into_iter()
        .any(|(path, text)| {
            path.to_string_lossy().contains("search")
                && text.contains("replication.limit")
                && text.contains("zeppelin")
        });
    assert!(found, "the table text is not in the search data");
}

/// A copy of the fixture project with a hidden page, a header that has only hidden symbols, and
/// each form of a reference to the hidden page in a public guide and in the notes of an API page.
/// Every hidden thing that this adds has "zebra" in its name.
fn zebra_project(extra_site: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let base = temp_site();
    for (path, _) in all_files(&fixtures.join("graph")) {
        let to = base.join(path.strip_prefix(&fixtures).unwrap());
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(&path, to).unwrap();
    }
    let toml = fs::read_to_string(fixtures.join("docatlas.toml")).unwrap();
    let site = format!("[site]\nbase_url = \"https://example.test/d\"\n{extra_site}");
    fs::write(
        base.join("docatlas.toml"),
        toml.replacen("[site]\n", &site, 1),
    )
    .unwrap();

    let mut index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixtures.join("symbols.json")).unwrap()).unwrap();
    let header = index["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "source/Net/include/atlas/net/Packet.h")
        .unwrap()
        .clone();
    let symbols = index["symbols"].as_array_mut().unwrap();
    let mut hidden = symbols
        .iter()
        .find(|s| s["id"] == "Atlas::Net::PacketHeader")
        .unwrap()
        .clone();
    hidden["id"] = "Atlas::Zebra::ZebraThing".into();
    hidden["qualified_name"] = "Atlas::Zebra::ZebraThing".into();
    hidden["name"] = "ZebraThing".into();
    hidden["module"] = "Zebra".into();
    hidden["header"] = "atlas/zebra/ZebraOnly.h".into();
    hidden["source"]["file"] = "source/Zebra/include/atlas/zebra/ZebraOnly.h".into();
    hidden["members"] = serde_json::json!([]);
    let mut file = header;
    file["path"] = hidden["source"]["file"].clone();
    symbols.push(hidden);
    symbols.sort_by_key(|s| s["qualified_name"].as_str().unwrap().to_string());
    let files = index["files"].as_array_mut().unwrap();
    files.push(file);
    files.sort_by_key(|f| f["path"].as_str().unwrap().to_string());
    fs::write(base.join("symbols.json"), index.to_string()).unwrap();
    fs::write(
        base.join("graph/api/Atlas.Zebra.ZebraThing.md"),
        "---\nsymbol: Atlas::Zebra::ZebraThing\nmodule: Zebra\naudience: internal\n---\n# Atlas::Zebra::ZebraThing\n",
    )
    .unwrap();
    fs::write(
        base.join("graph/guides/zebrapage.md"),
        "---\ntitle: Zebra hidden title\naudience: internal\n---\n\n# Zebra hidden title\n",
    )
    .unwrap();

    // (a) a link, (b) a wiki link, (c) raw HTML, (d) an image, (e) a link over a title line.
    let forms = |page: &str, id: &str| {
        let entity = page.replace('z', "&#122;");
        let hex = page.replace('z', "&#x7A;");
        let own = format!("{id}.html");
        let paragraph = format!(
            "Form a: [the thing]({page}) and [by reference][zz].\n\
             Form b: [[{id}]] and [[{id}|labelled thing]].\n\
             Form c: <a href='{page}'>single</a> <A HREF={page}>upper</A>\n\
             Form f: <object data=\"{page}\"></object> <img srcset=\"{page} 2x\"> \
             <source srcset=\"a.png 1x, {page} 2x\"> <video poster=\"{page}\"></video>\n\
             Form g: <form action=\"{page}\"><button formaction={page}>b</button></form> \
             <svg><a xlink:href=\"{page}\"><text>x</text></a></svg>\n\
             Form h: <a href=\"{entity}\">entity</a> <img src='{hex}'>\n\
             Form i: [own](https://example.test/d/{own}) [old](http://example.test/d/1.0.0/{own}) \
             <https://example.test/d/{own}> <a href=\"https://example.test/d/{own}\">raw</a>\n\
             Form k: <a href=\"/d/{own}\">root</a> [root too](/d/{own}) [old root](/d/1.0.0/{own}) \
             <img src='/d/{own}'>\n\
             Form j: text <!-- zebrapage inline --> on.\n\n\
             <!-- zebrapage note\nInjectLoss -->\n\n\
             Form d: ![picture]({page})\n\
             Form e: see [a\nlink]({page}) end.\n\n\
             <div>\n[block]({page}) <a\nhref=\"{page}\">split</a>\n</div>\n"
        );
        let callout: String = paragraph.lines().map(|l| format!("> {l}\n")).collect();
        format!(
            "\n{paragraph}\n> [!NOTE] See [a\n> link]({page}) end\n> [!TIP] [[{id}]]\n{callout}\n[zz]: {page}\n"
        )
    };
    let guide = base.join("graph/guides/connect.md");
    let text = fs::read_to_string(&guide).unwrap();
    fs::write(
        &guide,
        format!(
            "{text}\n## Read [more](zebrapage.md) now\n{}",
            forms("zebrapage.md", "guides/zebrapage")
        ),
    )
    .unwrap();
    let api = base.join("graph/api/Atlas.Net.Client.md");
    let text = fs::read_to_string(&api).unwrap();
    let end = "<!-- END HUMAN: Atlas::Net::Client -->";
    assert!(text.contains(end));
    let notes = forms("../guides/zebrapage.md", "guides/zebrapage");
    fs::write(&api, text.replacen(end, &format!("{notes}{end}"), 1)).unwrap();
    base
}

/// The names that a public build of the fixture must not have, from its index and its guides.
fn fixture_secrets() -> Vec<String> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixtures.join("symbols.json")).unwrap()).unwrap();
    // [shown, hidden] names of all symbols and members.
    let mut names: [std::collections::BTreeSet<String>; 2] = Default::default();
    let mut secrets = Vec::new();
    let mut todo: Vec<&serde_json::Value> = index["symbols"].as_array().unwrap().iter().collect();
    let top = todo.len();
    let mut at = 0;
    while at < todo.len() {
        let symbol = todo[at];
        let hidden = symbol["audience"] != "public";
        for key in ["qualified_name", "name"] {
            names[usize::from(hidden)].insert(symbol[key].as_str().unwrap().to_string());
        }
        if hidden && at < top {
            // The page file of the symbol.
            secrets.push(
                symbol["qualified_name"]
                    .as_str()
                    .unwrap()
                    .replace("::", "."),
            );
        }
        todo.extend(symbol["members"].as_array().into_iter().flatten());
        at += 1;
    }
    let [shown, hidden] = names;
    secrets.extend(hidden.difference(&shown).cloned());
    for (path, text) in all_files(&fixtures.join("graph")) {
        let id = path
            .strip_prefix(fixtures.join("graph"))
            .unwrap()
            .with_extension("")
            .to_string_lossy()
            .replace('\\', "/");
        if id.starts_with("api/") || text.lines().any(|l| l.trim_end() == "audience: public") {
            continue;
        }
        let title = text.lines().find_map(|l| l.strip_prefix("# ")).unwrap();
        secrets.push(title.trim().to_string());
        secrets.push(id);
    }
    for must in [
        "Atlas::Net::PacketHeader",
        "Atlas.Net.PacketHeader",
        "InjectLoss",
        "Corrupt",
        "guides/debug-network",
        "Debug the network",
        "reference/glossary",
    ] {
        assert!(
            secrets.iter().any(|s| s == must),
            "no {must} in {secrets:?}"
        );
    }
    secrets
}

/// Fails when a file name or a file below `out` has one of the secrets or "zebra".
fn assert_no_secret(out: &Path, secrets: &[String]) {
    for (path, raw) in all_files(out) {
        let name = path
            .strip_prefix(out)
            .unwrap()
            .to_string_lossy()
            .to_string();
        // Take the tags out: the highlighter splits a signature.
        let mut text = String::new();
        for part in raw.split('<') {
            text.push_str(part.split_once('>').map_or(part, |(_, t)| t));
        }
        for found in [&name, &raw, &text] {
            assert!(
                !found.to_lowercase().contains("zebra"),
                "{name} names a zebra"
            );
            for secret in secrets {
                assert!(!found.contains(secret.as_str()), "{name} names {secret}");
            }
        }
        // The search shards have the words of a name in lower case.
        if name.replace('\\', "/").contains("_docatlas/search/terms/") {
            for word in ["packetheader", "injectloss", "zebrathing"] {
                assert!(
                    !raw.contains(&format!("\"{word}\"")),
                    "{name} has the term {word}"
                );
            }
        }
    }
}

fn build_zebra(base: &Path, args: &[&str]) -> std::process::Output {
    let mut all = vec!["--index", "symbols.json"];
    all.extend(args);
    let out = build_in(base, &all);
    assert!(out.status.success(), "{out:?}");
    out
}

#[test]
fn no_file_of_a_public_build_names_anything_gated() {
    let secrets = fixture_secrets();
    for (links, extra) in [("text", ""), ("mark", "gated_links = \"mark\"\n")] {
        let base = zebra_project(extra);
        let plain = build_zebra(&base, &["--audience", "public", "--out", "plain"]);
        let stderr = String::from_utf8_lossy(&plain.stderr);
        assert!(!stderr.contains("not in the site"), "{stderr}");
        build_zebra(
            &base,
            &[
                "--audience",
                "public",
                "--out",
                "versioned",
                "--version",
                "1.0.0",
            ],
        );
        for (out, prefix) in [("plain", ""), ("versioned", "1.0.0/")] {
            let out = base.join(out);
            for file in [
                "_docatlas/map-data.js",
                "_docatlas/map.html",
                "_docatlas/nav-data.js",
                "_docatlas/search/meta.js",
                "sitemap.xml",
                ".docatlas-files.json",
            ] {
                assert!(out.join(format!("{prefix}{file}")).is_file(), "{file}");
            }
            assert_no_secret(&out, &secrets);
        }
        for file in [
            "versions.json",
            "versions.js",
            "index.html",
            "404.html",
            "1.0.0/_docatlas/pages.js",
        ] {
            assert!(base.join("versioned").join(file).is_file(), "{file}");
        }
        let label = "<span class=\"da-gated\">not in this edition</span>";
        for page in ["guides/connect.html", "api/Atlas.Net.Client.html"] {
            let html = fs::read_to_string(base.join("plain").join(page)).unwrap();
            assert!(html.contains("Form a: the thing"), "{page}");
            // The title of the callout has the whole text of the link that went over its line.
            assert!(html.contains("See a link"), "{page}");
            assert_eq!(html.contains(label), links == "mark", "{page}");
            if links == "text" {
                assert!(
                    html.contains("Form b: another page and labelled thing"),
                    "{page}"
                );
            } else {
                assert!(html.contains(&format!("the thing{label}")), "{page}");
                assert!(html.contains(&format!("Form b: {label} and")), "{page}");
            }
        }
        // The same test sees the names in the internal build.
        build_zebra(&base, &["--audience", "internal", "--out", "all"]);
        let files = all_files(&base.join("all"));
        for word in ["\"zebrathing\"", "\"injectloss\""] {
            assert!(files.iter().any(|(p, t)| p
                .to_string_lossy()
                .replace('\\', "/")
                .contains("search/terms/")
                && t.contains(word)));
        }
    }
}

/// A public guide with `body`, next to a hidden page, and the fixture index.
fn leveled_project(body: &str) -> PathBuf {
    let base = small_project("[audience]\nlevels = [\"public\", \"internal\"]\n");
    fs::write(
        base.join("graph/index.md"),
        format!("---\naudience: public\n---\n# Home\n\n{body}\n"),
    )
    .unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    fs::copy(fixtures.join("symbols.json"), base.join("symbols.json")).unwrap();
    base
}

#[test]
fn a_gated_name_in_public_text_warns_and_strict_audience_stops() {
    let base = leveled_project("Call `InjectLoss`.\n\nRead Atlas::Net::PacketHeader first.");
    let public = ["--audience", "public", "--out", "out"];
    let out = build_zebra(&base, &public);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("index.md:8: the text names Atlas::Net::PacketHeader"),
        "{stderr}"
    );
    assert_eq!(stderr.matches("the text names").count(), 1, "{stderr}");

    let strict = build_in(
        &base,
        &[
            "--index",
            "symbols.json",
            "--audience",
            "public",
            "--out",
            "strict",
            "--strict-audience",
        ],
    );
    assert_eq!(strict.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&strict.stderr);
    assert!(
        stderr.contains("error: ") && stderr.contains("index.md:8"),
        "{stderr}"
    );
    assert!(!base.join("strict").exists(), "a failed build wrote files");

    let all = build_zebra(
        &base,
        &[
            "--audience",
            "internal",
            "--out",
            "all",
            "--strict-audience",
        ],
    );
    assert!(!String::from_utf8_lossy(&all.stderr).contains("the text names"));
}

#[test]
fn an_unknown_audience_names_the_file() {
    let base = leveled_project("Text.");
    fs::write(
        base.join("graph/other.md"),
        "---\nid: renamed\naudience: nobody\n---\n# Other\n",
    )
    .unwrap();
    let out = build_in(&base, &["--out", "out"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("other.md") && stderr.contains("nobody"),
        "{stderr}"
    );
}

#[test]
fn the_top_bar_names_the_audience_only_when_the_project_has_levels() {
    let label = |base: &Path, args: &[&str]| {
        let out = build_in(base, args);
        assert!(out.status.success(), "{out:?}");
        let html = fs::read_to_string(base.join("out/index.html")).unwrap();
        html.split("class=\"da-audience ")
            .nth(1)
            .map(|rest| rest.split('<').next().unwrap().to_string())
    };
    assert_eq!(label(&small_project(""), &["--out", "out"]), None);
    let base = leveled_project("Text.");
    assert_eq!(
        label(&base, &["--audience", "public", "--out", "out"]).unwrap(),
        "da-badge da-badge-public\">public"
    );
    assert_eq!(
        label(&base, &["--out", "out"]).unwrap(),
        "da-badge da-badge-restricted\">internal"
    );
}

#[test]
fn author_comments_are_in_no_build_and_code_keeps_its_comments() {
    let base = leveled_project(
        "Text <!-- remarkone --> here.\n\n<!-- remarktwo\n## remarkthree\n-->\n\n## Part <!-- remarkfour -->\n\n`<!-- inline kept -->`\n\n```html\n<!-- block kept -->\n```",
    );
    build_zebra(&base, &["--audience", "internal", "--out", "out"]);
    let files = all_files(&base.join("out"));
    assert!(files.iter().all(|(_, text)| !text.contains("remark")));
    let html = fs::read_to_string(base.join("out/index.html")).unwrap();
    assert!(
        html.contains("inline kept") && html.contains("block kept"),
        "{html}"
    );
    assert!(html.contains("id=\"part\""), "{html}");
}

#[test]
fn a_longer_name_and_an_operator_below_a_gated_symbol_are_reported() {
    let base = leveled_project(
        "Atlas::Net::PacketHeader::Nested\n\nAtlas::Net::PacketHeader2 xAtlas::Net::PacketHeader\n\nAtlas::Net::PacketHeader::operator==",
    );
    let public = ["--audience", "public", "--out", "out"];
    let stderr = String::from_utf8(build_zebra(&base, &public).stderr).unwrap();
    for line in [6, 10] {
        let want = format!("index.md:{line}: the text names Atlas::Net::PacketHeader,");
        assert!(stderr.contains(&want), "{stderr}");
    }
    assert_eq!(stderr.matches("the text names").count(), 2, "{stderr}");

    // The operator is gated itself: only the longer name is reported.
    let path = base.join("symbols.json");
    let mut index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let symbols = index["symbols"].as_array_mut().unwrap();
    let owner = symbols
        .iter_mut()
        .find(|s| s["id"] == "Atlas::Net::PacketHeader")
        .unwrap();
    let mut operator = owner["members"][0].clone();
    operator["id"] = "Atlas::Net::PacketHeader::operator==(int)".into();
    operator["qualified_name"] = "Atlas::Net::PacketHeader::operator==".into();
    operator["name"] = "operator==".into();
    operator["kind"] = "function".into();
    operator["members"] = serde_json::json!([]);
    owner["members"].as_array_mut().unwrap().push(operator);
    fs::write(&path, index.to_string()).unwrap();
    let stderr = String::from_utf8(build_zebra(&base, &public).stderr).unwrap();
    assert!(
        stderr.contains("index.md:10: the text names Atlas::Net::PacketHeader::operator==,"),
        "{stderr}"
    );
    assert_eq!(stderr.matches("the text names").count(), 2, "{stderr}");
}

#[test]
fn strict_audience_needs_the_index_below_the_last_level() {
    let base = leveled_project("Read Atlas::Net::PacketHeader.");
    fs::remove_file(base.join("symbols.json")).unwrap();
    let strict = ["--audience", "public", "--out", "out", "--strict-audience"];
    let out = build_in(&base, &strict);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("docatlas index"), "{stderr}");
    assert!(!base.join("out").exists());
    for args in [
        &["--audience", "public", "--out", "out"][..],
        &[
            "--audience",
            "internal",
            "--out",
            "all",
            "--strict-audience",
        ][..],
    ] {
        let out = build_in(&base, args);
        assert!(out.status.success(), "{out:?}");
    }
}

#[test]
fn strict_audience_checks_all_outputs_before_it_writes_one() {
    let base = leveled_project("Read Atlas::Net::PacketHeader.");
    let path = base.join("docatlas.toml");
    let mut toml = fs::read_to_string(&path).unwrap();
    for level in ["internal", "public"] {
        toml.push_str(&format!(
            "[[output]]\nname = \"{level}\"\naudience = \"{level}\"\nout = \"site-{level}\"\n"
        ));
    }
    fs::write(&path, toml).unwrap();
    let out = build_in(&base, &["--index", "symbols.json", "--strict-audience"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!base.join("site-internal").exists() && !base.join("site-public").exists());
    let out = build_in(&base, &["--index", "symbols.json"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.matches("the text names").count(), 1, "{stderr}");
    assert!(base.join("site-internal/index.html").is_file());
    assert!(base.join("site-public/index.html").is_file());
}

/// The HTML of the start page of a public build, and the folder of the site.
fn built_home(body: &str, extra_site: &str, mode: &str) -> (String, PathBuf) {
    let base = temp_site();
    fs::create_dir_all(base.join("graph")).unwrap();
    fs::write(
        base.join("docatlas.toml"),
        format!("[project]\nname = \"P\"\n[graph]\nroot = \"graph\"\n[audience]\nlevels = [\"public\", \"internal\"]\ndefault = \"public\"\n[site]\ngated_links = \"{mode}\"\n{extra_site}"),
    )
    .unwrap();
    let home = format!("---\naudience: public\n---\n# Home\n\n{body}\n");
    fs::write(base.join("graph/index.md"), home).unwrap();
    fs::write(
        base.join("graph/zebrapage.md"),
        "---\naudience: internal\n---\n# Z\n",
    )
    .unwrap();
    let out = build_in(&base, &["--audience", "public", "--out", "out"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let site = base.join("out");
    let page = fs::read_to_string(site.join("index.html")).unwrap();
    let start = page.find("da-doc-content\">").unwrap();
    let end = start + page[start..].find("<nav").unwrap();
    (page[start..end].to_string(), site)
}

#[test]
fn removed_comments_and_tags_leave_the_blocks_as_they_were() {
    // Each body with the HTML that it gives, apart from its line ends and the spaces at them.
    let two_lists = "<ul><li>a</li></ul><ul><li>b</li></ul>";
    let cases = [
        (
            "<table>\n  <tr>\n    <!-- zebraremark -->\n    <td>x</td>\n  </tr>\n</table>",
            "<table><tr><td>x</td></tr></table>",
        ),
        (
            "<div>\n  <ul>\n    <!-- zebraremark\n    more -->\n    <li>one</li>\n  </ul>\n</div>",
            "<div><ul><li>one</li></ul></div>",
        ),
        (
            "- a\n\n<!-- zebraremark -->\n\n- b\n\n<!-- -->\n\n    code",
            "<ul><li>a</li></ul><ul><li>b</li></ul><pre class=\"da-code\"><code>code</code></pre>",
        ),
        ("- a\n  <!-- zebraremark -->\n- b", "<ul><li>a</li><li>b</li></ul>"),
        (
            "one <!-- zebraremark\nzebraremark\nzebraremark --> two\nthree",
            "<p>onetwothree</p>",
        ),
        ("one\n<!-- zebraremark -->\ntwo", "<p>one</p><p>two</p>"),
        (
            "- <!-- zebraremark -->\n\n> <!-- zebraremark\n>\n> zebraremark -->\n> q",
            "<ul><li></li></ul><blockquote><p>q</p></blockquote>",
        ),
        (
            "## <!-- zebraremark --> Head\n\n<!-- zebraremark\n\n# not a head",
            "<h2><a id=\"head\" class=\"da-anchor\" href=\"#head\"></a> Head</h2>",
        ),
        (
            "<table>\n  <tr>\n    <td>\n    <img src=\"zebrapage.md\">\n    <b>x</b>\n    </td>\n  </tr>\n</table>",
            "<table><tr><td><b>x</b></td></tr></table>",
        ),
        ("- a\n\n![](zebrapage.md)\n\n- b", two_lists),
        ("- a\n\n[r]: zebrapage.md\n\n- b", two_lists),
        ("one\n<img src=\"zebrapage.md\">\ntwo", "<p>onetwo</p>"),
        ("one\n![](zebrapage.md)\ntwo", "<p>onetwo</p>"),
    ];
    for (body, want) in cases {
        for mode in ["text", "mark"] {
            let (html, site) = built_home(body, "", mode);
            assert_no_secret(&site, &["zebra".to_string(), "\u{E001}".to_string()]);
            // The label of a left out image is a paragraph of its own.
            if mode == "mark" && html.contains("da-gated") {
                assert!(!html.contains("<pre"), "{body}: {html}");
                continue;
            }
            let got: String = html.lines().map(str::trim).collect();
            let got = got
                .strip_prefix("da-doc-content\">")
                .and_then(|g| g.strip_suffix("</div>"));
            assert_eq!(got, Some(want), "{mode}: {body}");
        }
    }
}

#[test]
fn a_removed_tag_keeps_the_kind_of_its_block() {
    // M stands for the place of the label. The spaces at the line ends do not count.
    let img = "<img src=\"zebrapage.md\">";
    let item = "<p>Screens:</p><ul><li>M</li><li>b</li></ul>";
    let cases = [
        // (a) A tag alone on its line opens a block up to the next empty line.
        (
            "<a href=\"zebrapage.md\">\n    <b>x</b>\n</a>\n\nend".to_string(),
            "<b>x</b>M<p>end</p>",
        ),
        (
            "<p>\n\n<a href=\"zebrapage.md\">\n    <b>x</b>\n</a>\n\n</p>".into(),
            "<p><b>x</b>M</p>",
        ),
        (
            "<object data=\"zebrapage.md\">\n    <p>x</p>\n</object>".into(),
            "M<p>x</p></object>",
        ),
        (
            "<iframe\n  src=\"zebrapage.md\">\n    x\n</iframe>".into(),
            "Mx</iframe>",
        ),
        (
            "<div>\n<a\n  href=\"zebrapage.md\"\n>\n    <b>x</b>\n</a\n>\n</div>".into(),
            "<div><b>x</b>M</div>",
        ),
        // (b) Two of them.
        (format!("{img}\n    {img}"), "MM"),
        (format!("<a href=\"zebrapage.md\">\n    {img}\n</a>"), "MM"),
        // (d) List items with nothing else.
        (format!("Screens:\n- {img}\n- b"), item),
        ("Screens:\n- ![](zebrapage.md)\n- b".into(), item),
        (
            format!("Screens:\n1. {img}\n2. b"),
            "<p>Screens:</p><ol><li>M</li><li>b</li></ol>",
        ),
        (
            format!("Screens:\n* {img}\n* b"),
            item,
        ),
        (format!("- {img}\n\n  text"), "<ul><li>M<p>text</p></li></ul>"),
        // The text of a link begins no block.
        (
            "[# x](zebrapage.md)\n\n[- y](zebrapage.md)".into(),
            "<p># xM</p><p>- yM</p>",
        ),
        (
            "- a\n\n[r]:\n  zebrapage.md\n  \"t\"\n\ntwo".into(),
            "<ul><li>a</li></ul><p>two</p>",
        ),
        // (e) A quoted comment in an HTML block.
        (
            "<ul>\n> <!-- x\n> y -->\n<li>i</li>".into(),
            "<ul>><li>i</li>",
        ),
        (
            format!("> [!TIP] {img}\n> text"),
            "<blockquote class=\"da-callout da-callout-tip\"><p class=\"da-callout-title\">TIP</p><p>text</p></blockquote>",
        ),
    ];
    let label = "<span class=\"da-gated\">not in this edition</span>";
    for (body, want) in &cases {
        for mode in ["text", "mark"] {
            let (html, site) = built_home(body, "", mode);
            assert_no_secret(&site, &["zebra".to_string(), "\u{E001}".to_string()]);
            let html = without_icons(&html);
            let got: String = html.lines().map(str::trim).collect();
            let got = got
                .strip_prefix("da-doc-content\">")
                .and_then(|g| g.strip_suffix("</div>"))
                .unwrap();
            let want = match mode {
                "mark" if want.contains(">TIP<") => want.replace("TIP<", &format!("{label}<")),
                "mark" => want.replace('M', label),
                _ => want.replace('M', ""),
            };
            assert_eq!(got, want, "{mode}: {body}");
        }
    }
}

#[test]
fn code_with_a_gated_name_does_not_become_live() {
    let img = "<img src=\"zebrapage.md\">";
    for body in [
        format!("> {img}\n> q\n    {img}\nend"),
        format!("text\n\n> {img}\n    {img}"),
    ] {
        for mode in ["text", "mark"] {
            let (html, _) = built_home(&body, "", mode);
            let code = "<code>&lt;img src=\"zebrapage.md\"&gt;";
            assert_eq!(html.matches("zebra").count(), 1, "{mode}: {body}: {html}");
            assert!(html.contains(code), "{mode}: {body}: {html}");
        }
    }
}

/// Every file of the site that is not a page, so also the search data.
fn data_text(site: &Path) -> String {
    all_files(site)
        .into_iter()
        .filter(|(path, _)| path.extension().is_none_or(|e| e != "html"))
        .map(|(_, text)| text)
        .collect()
}

#[test]
fn the_text_of_the_author_beside_a_removed_part_stays() {
    // Each body with its HTML and its search text. M stands for the place of the label.
    let cases = [
        (
            "Set max=![](zebrapage.md) here",
            "Set max=M here",
            "Set max= here",
        ),
        (
            "Set max=<img src=\"zebrapage.md\"> here",
            "Set max=M here",
            "Set max= here",
        ),
        ("x=[1](zebrapage.md)", "x=1M", "x=1"),
        ("x=[[zebrapage|2]]", "x=2M", "x=2"),
        (
            "Go ![](zebrapage.md)-->next",
            "Go M--&gt;next",
            "Go -->next",
        ),
        (
            "Go [1](zebrapage.md)-->next",
            "Go 1M--&gt;next",
            "Go 1-->next",
        ),
        (
            "Go <img src=\"zebrapage.md\">-->next",
            "Go M--&gt;next",
            "Go -->next",
        ),
        ("\\<!--![](zebrapage.md) next", "&lt;!--M next", "<!-- next"),
        (
            "\\<!--[1](zebrapage.md) next",
            "&lt;!--1M next",
            "<!--1 next",
        ),
        ("a \\<b ![](zebrapage.md) c", "a &lt;b M c", "<b  c"),
        (
            "see [a]: ![](zebrapage.md) c",
            "see [a]: M c",
            "see [a]:  c",
        ),
    ];
    let label = "<span class=\"da-gated\">not in this edition</span>";
    for (body, want, found) in cases {
        for mode in ["text", "mark"] {
            let (html, site) = built_home(body, "", mode);
            assert_no_secret(
                &site,
                &[
                    "zebra".to_string(),
                    "\u{E000}".to_string(),
                    "\u{E001}".to_string(),
                    "\u{E002}".to_string(),
                ],
            );
            let want = want.replace('M', if mode == "mark" { label } else { "" });
            assert!(
                html.contains(&format!("<p>{want}</p>")),
                "{mode}: {body}: {html}"
            );
            let data = data_text(&site);
            assert!(data.contains(found), "{mode}: {body}: no {found:?}");
        }
    }
}

#[test]
fn a_heading_and_a_title_with_only_a_gated_image_have_an_address_and_a_name() {
    for mode in ["text", "mark"] {
        let body = "## ![](zebrapage.md)\n\nbelow\n\n## Next\n\n## <img src=\"zebrapage.md\">";
        let (html, site) = built_home(body, "", mode);
        assert!(html.contains("id=\"section\""), "{mode}: {html}");
        assert!(html.contains("id=\"section-2\""), "{mode}: {html}");
        assert!(html.contains("id=\"next\""), "{mode}: {html}");
        for (path, text) in all_files(&site) {
            for empty in ["id=\"\"", "href=\"#\"", "\"section\",\"\""] {
                assert!(!text.contains(empty), "{mode}: {}: {empty}", path.display());
            }
        }
    }
}

#[test]
fn an_arrow_in_front_of_a_tag_is_no_quote_mark() {
    for mode in ["text", "mark"] {
        let body = "<table>\n    --><a href=\"zebrapage.md\"\n    >-->end";
        let (html, _) = built_home(body, "", mode);
        assert_eq!(html.matches("-->").count(), 2, "{mode}: {html}");
        assert!(html.contains("end"), "{mode}: {html}");
    }
}

#[test]
fn every_page_has_a_menu_button_for_the_sidebar() {
    let out = temp_site();
    run_build(&out);
    let mut pages = Vec::new();
    collect_html(&out, &mut pages);
    let mut checked = 0;
    for path in pages {
        let rel = path
            .strip_prefix(&out)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "404.html" {
            continue;
        }
        let html = fs::read_to_string(&path).unwrap();
        let after = html
            .split("<button type=\"button\" class=\"da-menu-btn\" id=\"da-menu-btn\"")
            .nth(1)
            .unwrap_or_else(|| panic!("{rel}: missing da-menu-btn"));
        let btn = after
            .split("</button>")
            .next()
            .unwrap_or_else(|| panic!("{rel}: unclosed da-menu-btn"));
        assert!(
            btn.contains("aria-expanded=\"false\""),
            "{rel}: menu button missing aria-expanded=\"false\": {btn}"
        );
        assert!(
            btn.contains("aria-label="),
            "{rel}: menu button missing aria-label: {btn}"
        );
        assert!(
            btn.contains("<svg ") && btn.contains("</svg>"),
            "{rel}: menu button missing inline SVG icon: {btn}"
        );
        checked += 1;
    }
    assert!(
        checked > 20,
        "expected many pages including guides, api, lists and map, checked {checked}"
    );
    let css = fs::read_to_string(out.join("_docatlas/style.css")).unwrap();
    assert!(css.contains(".da-menu-btn{display:none}"));
    assert!(css.contains("@media(max-width:768px)"));
    assert!(css.contains(".da-menu-btn{display:inline-flex}"));
    let js = fs::read_to_string(out.join("_docatlas/site.js")).unwrap();
    assert!(js.contains("da-menu-btn"));
    assert!(js.contains("da-sidebar-open"));
    assert!(js.contains("aria-expanded"));

    // Also check a generated landing page (home.html) when there is no home node.
    let base = temp_site();
    let graph = base.join("graph");
    fs::create_dir_all(graph.join("guides")).unwrap();
    fs::write(
        graph.join("guides/intro.md"),
        "---\ntitle: Intro\n---\n\n# Intro\n",
    )
    .unwrap();
    fs::write(
        base.join("docatlas.toml"),
        "[project]\nname = \"Demo\"\n[graph]\nroot = \"graph\"\n",
    )
    .unwrap();
    let landing = temp_site();
    assert!(Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args(["build", "--config"])
        .arg(base.join("docatlas.toml"))
        .arg("--root")
        .arg(&graph)
        .arg("--out")
        .arg(&landing)
        .status()
        .unwrap()
        .success());
    let home = fs::read_to_string(landing.join("index.html")).unwrap();
    assert!(home.contains("da-home"), "expected generated home.html");
    assert!(home.contains("id=\"da-menu-btn\""));
    assert!(home.contains("aria-expanded=\"false\""));
}

#[test]
fn guide_first_h1_is_not_repeated_in_body() {
    let base = temp_site();
    let graph = base.join("graph");
    fs::create_dir_all(graph.join("guides")).unwrap();
    fs::write(
        graph.join("guides/other.md"),
        "---\ntitle: Other page\n---\n\n# Other page\n\nOther body.\n",
    )
    .unwrap();
    fs::write(
        graph.join("guides/setup.md"),
        "---\ntitle: Setup guide\n---\n\n# Heading with `inline_code` and [Other](other.md) and [[other|Wiki]]\n\nFirst paragraph.\n\n## Next section\n\nSection body.\n",
    )
    .unwrap();
    fs::write(
        base.join("docatlas.toml"),
        "[project]\nname = \"Demo\"\n[graph]\nroot = \"graph\"\n",
    )
    .unwrap();
    let out = temp_site();
    assert!(Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args(["build", "--config"])
        .arg(base.join("docatlas.toml"))
        .arg("--root")
        .arg(&graph)
        .arg("--out")
        .arg(&out)
        .status()
        .unwrap()
        .success());
    let html = fs::read_to_string(out.join("guides/setup.html")).unwrap();
    assert!(html.contains("<h1 class=\"da-doc-title\">Setup guide</h1>"));
    let body = html
        .split("<div class=\"da-doc-content\">\n")
        .nth(1)
        .and_then(|s| s.split("\n</div>").next())
        .expect("da-doc-content");
    assert!(body.starts_with("<p>First paragraph.</p>"), "{body}");
    for omitted in ["Heading with", "inline_code", "Other", "other.html", "Wiki"] {
        assert!(
            !body.contains(omitted),
            "{omitted} leaked into body: {body}"
        );
    }
    assert!(body.contains("id=\"next-section\""), "{body}");
}

/// Builds the files of a graph. Returns the folder of the site and the warnings.
fn build_graph(files: &[(&str, &str)]) -> (PathBuf, String) {
    let base = temp_site();
    let graph = base.join("graph");
    for (path, text) in files {
        let path = graph.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(
        base.join("docatlas.toml"),
        "[project]\nname = \"Demo\"\n[graph]\nroot = \"graph\"\n",
    )
    .unwrap();
    let out = temp_site();
    let output = build_in(&base, &["--out", out.to_str().unwrap()]);
    let warnings = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{warnings}");
    (out, warnings)
}

fn anchored(level: usize, slug: &str, text: &str) -> String {
    format!("<h{level}><a id=\"{slug}\" class=\"da-anchor\" href=\"#{slug}\"></a>{text}</h{level}>")
}

fn assert_no_id_twice(html: &str) {
    let mut seen = std::collections::BTreeSet::new();
    for part in html.split(" id=\"").skip(1) {
        let id = part.split('"').next().unwrap();
        assert!(seen.insert(id), "id twice: {id}\n{html}");
    }
}

#[test]
fn headings_in_notes_of_an_api_page_stay_with_their_own_anchor() {
    let page = "---\nsymbol: Demo::File\nkind: class\nmodule: core\n---\n\n# Demo::File\n\n\
<!-- BEGIN GENERATED: signature -->\n```cpp\nclass File\n```\n<!-- END GENERATED: signature -->\n\n\
<!-- BEGIN GENERATED: comment -->\nA file.\n<!-- END GENERATED: comment -->\n\n\
<!-- BEGIN HUMAN: Demo::File -->\n# Usage\n\nOpen it.\n\n# Limits\n\nOne.\n\n## Deep\n\nd\n\n# Members\n\n# Description\n<!-- END HUMAN: Demo::File -->\n\n\
# Usage\n\nLoose text.\n\n\
## Members\n\n<!-- BEGIN GENERATED: members -->\n### Demo::File::Read()\n\n```cpp\nint Read();\n```\n\nReads.\n\n#### In comment\n<!-- END GENERATED: members -->\n\n\
## Member Documentation\n\n### Demo::File::Read()\n\n\
<!-- BEGIN HUMAN: Demo::File::Read() -->\n# Read notes\n\n# Usage\n<!-- END HUMAN: Demo::File::Read() -->\n";
    let (out, warnings) = build_graph(&[("README.md", "# Home\n"), ("api/File.md", page)]);
    assert!(!warnings.contains("heading"), "{warnings}");
    let html = fs::read_to_string(out.join("api/File.html")).unwrap();
    for (level, slug, text) in [
        (1, "usage", "Usage"),
        (1, "limits", "Limits"),
        (2, "deep", "Deep"),
        (1, "members", "Members"),
        (1, "description", "Description"),
        (1, "usage-2", "Usage"),
        (4, "in-comment", "In comment"),
        (1, "read-notes", "Read notes"),
        (1, "usage-3", "Usage"),
    ] {
        let want = anchored(level, slug, text);
        assert!(html.contains(&want), "{want}\n{html}");
    }
    // The section of the layout has the address of its own heading in the page file.
    assert!(html.contains("id=\"members-2\"><h2>Members</h2>"), "{html}");
    assert_no_id_twice(&html);
}

#[test]
fn only_the_heading_that_the_page_shows_as_title_is_dropped() {
    let (out, _) = build_graph(&[
        ("README.md", "# Home\n"),
        (
            "g/late.md",
            "---\ntitle: Front title\n---\n\nIntro.\n\n# Part A\n\nText A.\n\n# Part B\n",
        ),
        (
            "g/list.md",
            "> # Quoted\n\n- # In list\n\n# Real\n\nBody.\n\n## Sub\n",
        ),
        (
            "g/same.md",
            "---\ntitle: Real t\n---\n\nIntro.\n\n# Real `t`\n\n## Sub\n",
        ),
        (
            "g/open.md",
            "---\ntitle: Other\n---\n\n<!-- note -->\n\n# Opening\n\n# Later\n",
        ),
        (
            "g/under.md",
            "Set *up*\n=====\n\nBody.\n\n# Real\n\n## Sub\n",
        ),
    ]);
    let body = |name: &str| {
        let html = fs::read_to_string(out.join(format!("g/{name}.html"))).unwrap();
        assert_no_id_twice(&html);
        let body = html.split("<div class=\"da-doc-content\">").nth(1).unwrap();
        body.split("<nav class=\"da-prev-next\"")
            .next()
            .unwrap()
            .to_string()
    };
    let late = body("late");
    assert!(late.contains(&anchored(1, "part-a", "Part A")), "{late}");
    assert!(late.contains(&anchored(1, "part-b", "Part B")), "{late}");
    let list = body("list");
    assert!(list.contains("<h1>Quoted</h1>"), "{list}");
    assert!(list.contains("<h1>In list</h1>"), "{list}");
    assert!(!list.contains("Real"), "{list}");
    assert!(list.contains(&anchored(2, "sub", "Sub")), "{list}");
    let same = body("same");
    assert!(same.contains("Intro.") && !same.contains("Real"), "{same}");
    assert!(same.contains(&anchored(2, "sub", "Sub")), "{same}");
    let open = body("open");
    assert!(!open.contains("Opening"), "{open}");
    assert!(open.contains(&anchored(1, "later", "Later")), "{open}");
    // The underlined heading is not the title: the graph took "Real".
    let under = body("under");
    assert!(under.contains("<h1>Set <em>up</em></h1>"), "{under}");
    assert!(!under.contains("Real"), "{under}");
    assert!(under.contains(&anchored(2, "sub", "Sub")), "{under}");
}

#[test]
fn emphasis_beside_a_gated_part_stays_emphasis() {
    // Each body with its HTML. M stands for the place of the label.
    let cases = [
        ("**Note:**[see](zebrapage.md)", "<strong>Note:</strong>seeM"),
        ("_a_[b](zebrapage.md)", "<em>a</em>bM"),
        ("**Note:**[[zebrapage|w]]", "<strong>Note:</strong>wM"),
        ("_a_![b](zebrapage.md)", "<em>a</em>bM"),
        ("**Note:**![](zebrapage.md)", "<strong>Note:</strong>M"),
        ("x [b](zebrapage.md)_a_", "x bM<em>a</em>"),
        ("x[_a_](zebrapage.md)y", "x<em>a</em>My"),
        ("[_a_](zebrapage.md)", "<em>a</em>M"),
        ("- [**a:**](zebrapage.md)b", "<strong>a:</strong>Mb"),
        ("**[see](zebrapage.md)**", "<strong>seeM</strong>"),
        ("[b](zebrapage.md)", "bM"),
        ("~~a.~~[b](zebrapage.md)", "<del>a.</del>bM"),
        ("## **a:**[b](zebrapage.md)", "<strong>a:</strong>bM"),
    ];
    let label = "<span class=\"da-gated\">not in this edition</span>";
    for (body, want) in cases {
        for mode in ["text", "mark"] {
            let (html, site) = built_home(body, "", mode);
            let secrets = ["zebra", "\u{E000}", "\u{E001}", "\u{E002}"];
            assert_no_secret(&site, &secrets.map(String::from));
            let want = want.replace('M', if mode == "mark" { label } else { "" });
            assert!(html.contains(&want), "{mode}: {body}: {html}");
            assert!(!html.contains("<!--"), "{mode}: {body}: {html}");
        }
    }
}

#[test]
fn a_heading_of_only_signs_has_an_address() {
    let (out, _) = build_graph(&[(
        "README.md",
        "# Home\n\n## !!!\n\none\n\n## Section\n\n## ???\n\ntwo\n\n## Content\n",
    )]);
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    for (slug, text) in [
        ("section-2", "!!!"),
        ("section", "Section"),
        ("section-3", "???"),
    ] {
        assert!(html.contains(&anchored(2, slug, text)), "{slug}: {html}");
        assert!(
            html.contains(&format!("href=\"#{slug}\">{text}</a>")),
            "{slug}: {html}"
        );
    }
    // The layout has no address that a heading can have.
    assert!(html.contains(&anchored(2, "content", "Content")), "{html}");
    assert_no_id_twice(&html);
    for (path, text) in all_files(&out) {
        for empty in ["id=\"\"", "href=\"#\""] {
            assert!(!text.contains(empty), "{}: {empty}", path.display());
        }
    }
}

#[test]
fn a_missing_link_gives_one_warning() {
    // The start page and the page of a folder are shown at two addresses, and there are two sites.
    let base = temp_site();
    fs::create_dir_all(base.join("graph/g")).unwrap();
    fs::write(
        base.join("docatlas.toml"),
        "[graph]\nroot = \"graph\"\n[[output]]\nname = \"a\"\naudience = \"public\"\nout = \"a\"\n\
         [[output]]\nname = \"b\"\naudience = \"internal\"\nout = \"b\"\n",
    )
    .unwrap();
    for (file, text) in [
        (
            "README.md",
            "[x](gone-home.md)\n\n> [!NOTE]\n> [x](gone-note.md)\n",
        ),
        ("g/README.md", "[x](gone-folder.md)\n"),
    ] {
        let text = format!("---\naudience: public\n---\n# T\n\n{text}");
        fs::write(base.join("graph").join(file), text).unwrap();
    }
    let out = build_in(&base, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    for target in ["gone-home.md", "gone-note.md", "gone-folder.md"] {
        assert_eq!(stderr.matches(target).count(), 1, "{target}: {stderr}");
    }
}

#[test]
fn a_start_page_in_a_folder_keeps_its_links() {
    let base = temp_site();
    fs::create_dir_all(base.join("graph/g")).unwrap();
    fs::write(
        base.join("docatlas.toml"),
        "[graph]\nroot = \"graph\"\n[site]\nhome = \"g/start\"\n",
    )
    .unwrap();
    let start = "# Start\n\n[b](b.md#sub) ![p](p.svg)\n";
    fs::write(base.join("graph/g/start.md"), start).unwrap();
    fs::write(base.join("graph/g/b.md"), "# B\n\n## Sub\n").unwrap();
    fs::write(base.join("graph/g/p.svg"), "<svg/>").unwrap();
    let out = build_in(&base, &["--out", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && !stderr.contains("warn"), "{stderr}");
    for (page, link, picture) in [
        ("index.html", "g/b.html#sub", "g/p.svg"),
        ("g/start.html", "b.html#sub", "p.svg"),
    ] {
        let html = fs::read_to_string(base.join("out").join(page)).unwrap();
        assert!(
            html.contains(&format!("<a href=\"{link}\">b</a>")),
            "{html}"
        );
        assert!(html.contains(&format!("<img src=\"{picture}\"")), "{html}");
    }
}

#[test]
fn a_printed_page_has_the_light_tokens() {
    let base = small_project(
        "[site.theme.dark]\ntext-primary = \"#eeeeee\"\n[site.theme.light]\ntext-primary = \"#111111\"\n",
    );
    assert!(build_in(&base, &["--out", "out"]).status.success());
    let css = fs::read_to_string(base.join("out/_docatlas/style.css")).unwrap();
    // Every dark token stands inside a rule that print does not read.
    for (dark, _) in css
        .match_indices("color-scheme:dark")
        .chain(css.match_indices("#eeeeee"))
    {
        let rule = css[..dark].rfind("@media").unwrap();
        assert!(
            css[rule..].starts_with("@media not print"),
            "{}",
            &css[rule..dark]
        );
    }
    let light = css.rfind("#111111").unwrap();
    let rule = css[..light].rfind("@media").unwrap();
    assert!(
        css[rule..].starts_with("@media print"),
        "{}",
        &css[rule..light]
    );
}

/// A description such as "see MoveCharacterWithCollisionResponse" made the page of a class wider than a phone.
#[test]
fn every_cell_of_the_member_table_can_wrap_on_a_narrow_screen() {
    let base = small_project("");
    assert!(build_in(&base, &["--out", "out"]).status.success());
    let css = fs::read_to_string(base.join("out/_docatlas/style.css")).unwrap();
    assert!(css.contains(".da-members-table td{overflow-wrap:anywhere}"));
}
