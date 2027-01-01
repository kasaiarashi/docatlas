//! End to end: C++ headers, `docatlas generate`, and the agent commands on the result.
#![cfg(feature = "lang-cpp")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// The engine suite with a guide and two sites. Its API folder has upper-case letters.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("docatlas-generate-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir(&fixtures().join("cpp/engine_suite"), &dir);
    let file = dir.join("docatlas.toml");
    let config = fs::read_to_string(&file).unwrap()
        + r#"
[project]
name = "Eng"

[graph]
root = "Docs"

[pages]
out = "Docs/API"

[site]
exclude = ["Drafts/**"]

[[output]]
name = "engine"
audience = "engine"
out = "out/engine"

[[output]]
name = "sdk"
audience = "sdk"
out = "out/sdk"
title = "Eng SDK"
"#;
    fs::write(file, config).unwrap();
    fs::create_dir_all(dir.join("Docs/Guides")).unwrap();
    fs::create_dir_all(dir.join("Docs/Drafts")).unwrap();
    fs::write(
        dir.join("Docs/Guides/my start.md"),
        "---\ntitle: Start\nwhen: you create an exported widget\naudience: sdk\n---\n# Start\n\nRead the API pages. `[[nodiscard]]` is code.\n",
    )
    .unwrap();
    fs::write(dir.join("Docs/Drafts/idea.md"), "# Idea\n").unwrap();
    dir
}

fn docatlas(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(args)
        .env_remove("DOCATLAS_ROOT")
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn ok(cwd: &Path, args: &[&str]) -> String {
    let out = docatlas(cwd, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(rel.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn headers_become_pages_a_site_and_nodes_for_agents() {
    let dir = project("e2e");
    // Every command finds the file from any folder below it.
    let sub = dir.join("Source/Core/Public");
    let report = ok(&sub, &["generate"]);
    assert!(report.contains("0 without a symbol"), "{report}");
    assert_eq!(report.matches("site: ").count(), 2, "{report}");

    let index: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join(".docatlas/symbols.json")).unwrap()).unwrap();
    let symbols = index["symbols"].as_array().unwrap();
    assert!(symbols.len() > 15);

    // Agents: the same graph and the same ids, without --root.
    let map = ok(&sub, &["map"]);
    let ids: Vec<&str> = map
        .lines()
        .map(|l| l.split(" | ").next().unwrap())
        .collect();
    let api: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|i| i.starts_with("API/"))
        .collect();
    assert_eq!(api.len(), symbols.len());
    let class = symbols
        .iter()
        .find(|s| s["kind"] == "class" && s["audience"] == "sdk")
        .unwrap();
    let name = class["qualified_name"].as_str().unwrap();
    let id = format!("API/{}", name.replace("::", "."));
    let found = ok(&sub, &["search", name]);
    assert!(found.starts_with(&format!("1. {id} ")), "{found}");
    assert!(ok(&sub, &["get", &id]).contains(name));
    let task = ok(&sub, &["search", "create an exported widget"]);
    assert!(task.starts_with("1. Guides/my start "), "{task}");
    let check = ok(&sub, &["check"]);
    assert!(!check.contains("API/"), "{check}");
    assert!(check.ends_with(" 0 dangling links\n"), "{check}");

    // A link by symbol name is an edge.
    let guide = dir.join("Docs/Guides/my start.md");
    let text = fs::read_to_string(&guide).unwrap();
    fs::write(&guide, format!("{text}\nUse [[{name}]].\n")).unwrap();
    ok(&sub, &["generate"]);
    assert!(ok(&sub, &["links", &id]).contains("Guides/my start | Start"));

    // The address of a page is its id, in both sites. Compare names: Windows ignores the case.
    let engine = files(&dir.join("out/engine"));
    for id in ids.iter().filter(|i| !i.starts_with("Drafts/")) {
        assert!(engine.contains_key(&format!("{id}.html")), "no page {id}");
    }
    assert!(!engine.keys().any(|k| k.starts_with("Drafts/")));
    let sdk = files(&dir.join("out/sdk"));
    let start = String::from_utf8(sdk["Guides/my start.html"].clone()).unwrap();
    assert!(start.contains("| Eng SDK</title>"));
    assert!(start.contains(&format!("href=\"../{id}.html\"")), "{start}");
    assert!(start.contains("<code>[[nodiscard]]</code>"), "{start}");
    for site in [&engine, &sdk] {
        assert_links(site);
    }

    // The SDK site has no engine-only name. A public name can contain a shorter secret one.
    let level = |s: &serde_json::Value| s["audience"].as_str().unwrap().to_string();
    let all: Vec<&serde_json::Value> = symbols
        .iter()
        .flat_map(|s| std::iter::once(s).chain(s["members"].as_array().into_iter().flatten()))
        .collect();
    let shown: Vec<&str> = all
        .iter()
        .filter(|s| level(s) == "sdk")
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    let secret: BTreeSet<&str> = all
        .iter()
        .filter(|s| level(s) == "engine")
        .map(|s| s["id"].as_str().unwrap())
        .filter(|id| !shown.iter().any(|s| s.contains(id)))
        .collect();
    assert!(secret.len() > 2, "{secret:?}");
    for (file, bytes) in &sdk {
        let text = String::from_utf8_lossy(bytes);
        for id in &secret {
            let html = id
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            assert!(
                !text.contains(*id) && !text.contains(&html),
                "{file} names {id}"
            );
        }
    }

    // A second run changes no byte and writes no file.
    let stamp = |p: &str| fs::metadata(dir.join(p)).unwrap().modified().unwrap();
    let watched = [
        ".docatlas/symbols.json",
        "out/sdk/index.html",
        "out/sdk/_docatlas/search/meta.js",
        "out/engine/API/index.html",
    ];
    let before: Vec<_> = watched.iter().map(|p| stamp(p)).collect();
    let tree = files(&dir);
    let report = ok(&dir, &["generate"]);
    assert!(report.contains(" 0 written,"), "{report}");
    assert_eq!(before, watched.iter().map(|p| stamp(p)).collect::<Vec<_>>());
    assert!(files(&dir) == tree, "a second run changed a file");
    let _ = fs::remove_dir_all(&dir);
}

/// Each relative link names a file with the same upper and lower case.
fn assert_links(site: &BTreeMap<String, Vec<u8>>) {
    for (file, bytes) in site.iter().filter(|(f, _)| f.ends_with(".html")) {
        let text = String::from_utf8_lossy(bytes);
        for part in text.split("href=\"").skip(1) {
            let href = part.split('"').next().unwrap();
            let path = href.split('#').next().unwrap().replace("%20", " ");
            if path.is_empty() || path == "/" || path.contains("://") {
                continue;
            }
            let mut parts: Vec<&str> = file.split('/').collect();
            parts.pop();
            for p in path.split('/') {
                match p {
                    ".." => assert!(parts.pop().is_some(), "{file}: {href} leaves the site"),
                    p => parts.push(p),
                }
            }
            let target = parts.join("/");
            assert!(site.contains_key(&target), "{file}: broken link {href}");
        }
    }
}

#[test]
fn the_api_can_stay_out_of_agent_search() {
    let dir = project("no-api");
    ok(&dir, &["generate"]);
    assert!(ok(&dir, &["map"]).contains("API/"));
    assert!(!ok(&dir, &["--no-api", "map"]).contains("API/"));
    let file = dir.join("docatlas.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        text.replace("root = \"Docs\"", "root = \"Docs\"\napi = false"),
    )
    .unwrap();
    assert!(!ok(&dir, &["map"]).contains("API/"));
    // The option holds with --root too, and an exact id still works.
    assert!(!ok(&dir, &["--root", "Docs", "map"]).contains("API/"));
    let page = fs::read_dir(dir.join("Docs/API")).unwrap().next().unwrap();
    let name = page.unwrap().file_name().to_string_lossy().to_string();
    let id = format!("API/{}", name.trim_end_matches(".md"));
    assert!(ok(&dir, &["get", &id]).contains(&id));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn generate_names_the_problem() {
    let dir = std::env::temp_dir().join(format!("docatlas-generate-bad-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let fail = |code: i32, word: &str| {
        let out = docatlas(&dir, &["generate"]);
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert_eq!(out.status.code(), Some(code), "{err}");
        assert!(err.contains(word), "{err}");
    };
    // No file here: the temporary folder must not be below a project.
    fail(2, "docatlas.toml");
    fs::write(dir.join("docatlas.toml"), "[grpah]\n").unwrap();
    fail(1, "grpah");
    fs::write(
        dir.join("docatlas.toml"),
        "[[source]]\nlanguage = \"cpp\"\nroot = \"src\"\n[pages]\nout = \"api\"\n",
    )
    .unwrap();
    fail(1, "not inside [graph] root");
    // Without sources it builds the markdown alone, and a damaged index is an error.
    fs::write(dir.join("docatlas.toml"), "").unwrap();
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/index.md"), "# Hello\nWorld\n").unwrap();
    ok(&dir, &["generate"]);
    let home = fs::read_to_string(dir.join("site/index.html")).unwrap();
    assert!(home.contains("World"), "{home}");
    fs::create_dir_all(dir.join(".docatlas")).unwrap();
    fs::write(dir.join(".docatlas/symbols.json"), "{").unwrap();
    fail(1, "symbols.json");
    let _ = fs::remove_dir_all(&dir);
}

/// C++, C# and Lua in one project, with names that two languages share.
#[cfg(all(feature = "lang-csharp", feature = "lang-lua"))]
#[test]
fn three_languages_become_one_graph_and_one_site() {
    let dir = project("languages");
    copy_dir(&fixtures().join("csharp/src"), &dir.join("Tools"));
    copy_dir(&fixtures().join("lua/games"), &dir.join("Games"));
    copy_dir(&fixtures().join("lua/stubs"), &dir.join("Stubs"));
    let write = |path: &str, text: &str| fs::write(dir.join(path), text).unwrap();
    // `Door` is a public C++ class and a restricted Lua class. `Twin` differs only by its separator.
    write(
        "Source/Core/Public/eng/30_door.h",
        "#pragma once\n/// A door of the engine.\nclass Door { public: void Open(); };\nnamespace Twin { class Lamp {}; }\n",
    );
    let shipped = fs::read_to_string(dir.join("shipped.txt")).unwrap();
    write("shipped.txt", &format!("{shipped}\neng/30_door.h\n"));
    write(
        "Tools/Lamp.cs",
        "namespace Twin;\n/// <summary>A lamp of the tools.</summary>\npublic class Lamp { public Door? Near; }\n",
    );
    write(
        "Stubs/door.lua",
        "---@meta\n---@class Door\nDoor = {}\nfunction Door.hidden_latch() end\n",
    );
    let file = dir.join("docatlas.toml");
    let config = fs::read_to_string(&file)
        .unwrap()
        .replace("[\"ENG_SDK\"]", "[\"ENG_SDK\", \"PublicApi\"]")
        .replace(
            "[\"ENG_ENGINE_ONLY\"]",
            "[\"ENG_ENGINE_ONLY\", \"InternalApi\"]",
        );
    let sources = r#"
[[source]]
language = "csharp"
root = "Tools"
module = "Tools"
audience = "sdk"

[[source]]
language = "lua"
root = "Games/{module}/scripts"
audience = "sdk"

[[source]]
language = "lua"
root = "Stubs"
module = "Stubs"
audience = "sdk"

[[source.override]]
headers = ["door.lua"]
audience = "engine"

[lua.require_roots]
"/Shared/" = "Games/Shared/scripts/"
"#;
    fs::write(&file, config + sources).unwrap();
    write(
        "Docs/Guides/gate.md",
        "---\ntitle: Open a gate from a widget\nwhen: you open a gate or count widgets\naudience: sdk\n---\n# Open a gate from a widget\n\nUse [[gate]], [[Acme.Members.Widget]] and [[Twin::Lamp]].\n",
    );

    let report = ok(&dir, &["generate"]);
    assert!(report.contains("0 without a symbol"), "{report}");

    // Each language is in the search by name, and a task still finds the guide first.
    for (query, id) in [
        ("Acme.Members.Widget", "API/Acme.Members.Widget"),
        ("Acme.Generics.Pair", "API/Acme.Generics.Pair-2-"),
        ("gate.open", "API/gate"),
        ("Shared.util.math.lerp", "API/Shared.util.math"),
        ("Twin::Lamp", "API/Twin.Lamp-"),
        ("open a gate from a widget", "Guides/gate"),
    ] {
        let found = ok(&dir, &["search", query]);
        assert!(found.starts_with(&format!("1. {id}")), "{query}: {found}");
    }
    let gate = ok(&dir, &["get", "API/gate"]);
    assert!(gate.contains("gate.open(integer, number)"), "{gate}");
    let links = ok(&dir, &["links", "Guides/gate"]);
    for id in ["API/gate", "API/Acme.Members.Widget", "API/Twin.Lamp-"] {
        assert!(links.contains(id), "{links}");
    }
    let check = ok(&dir, &["check"]);
    assert!(check.ends_with(" 0 dangling links\n"), "{check}");

    let engine = files(&dir.join("out/engine"));
    let sdk = files(&dir.join("out/sdk"));
    assert_links(&engine);
    assert_links(&sdk);
    let page = |site: &BTreeMap<String, Vec<u8>>, start: &str, text: &str| {
        let found: Vec<String> = site
            .iter()
            .filter(|(f, _)| f.starts_with(start) && f.ends_with(".html"))
            .map(|(_, b)| String::from_utf8(b.clone()).unwrap())
            .filter(|t| t.contains(text))
            .collect();
        assert_eq!(found.len(), 1, "pages {start}* with {text}");
        found[0].clone()
    };
    // Pages with one name keep the data of their own language.
    let cpp = page(&engine, "API/Door-", "A door of the engine.");
    assert!(cpp.contains("#include &lt;eng/30_door.h&gt;"), "{cpp}");
    let lua = page(&engine, "API/Door-", "hidden_latch");
    assert!(lua.contains("Stubs/door.lua"), "{lua}");
    assert!(!lua.contains("#include"), "{lua}");
    let lamp = page(&engine, "API/Twin.Lamp-", "A lamp of the tools.");
    assert!(lamp.contains("Tools/Lamp.cs"), "{lamp}");
    page(&sdk, "API/Door-", "A door of the engine.");
    for (file, bytes) in &sdk {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains("hidden_latch"), "{file} names a Lua secret");
    }

    let tree = files(&dir);
    let report = ok(&dir, &["generate"]);
    assert!(report.contains(" 0 written,"), "{report}");
    assert!(files(&dir) == tree, "a second run changed a file");
    let _ = fs::remove_dir_all(&dir);
}

/// Generated code can nest deeper than the stack of a normal thread allows.
#[test]
fn deep_nesting_does_not_stop_the_index() {
    let dir = std::env::temp_dir().join(format!("docatlas-deep-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let n = 20_000;
    let text = format!(
        "int a = {}1{};\nclass After {{}};\n",
        "(".repeat(n),
        ")".repeat(n)
    );
    fs::write(dir.join("deep.h"), text).unwrap();
    let json = ok(
        &dir,
        &["index", "--lang", "cpp", "--root", ".", "--out", "-"],
    );
    assert!(json.contains("\"After\""));
    let _ = fs::remove_dir_all(&dir);
}
