//! Every link of a built site has a target: navigation groups and linked files. Lane `site`.

use std::collections::BTreeSet;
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
        "docatlas-site-links-{}-{nanos}-{seq}",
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

/// The copied files: those that docatlas does not make itself.
fn copied(site: &Path) -> Vec<String> {
    let made = |name: &str| {
        name.starts_with("_docatlas/") || name.starts_with('.') || name.ends_with(".html")
    };
    let names = files(site).into_iter().map(|(name, _)| name);
    names.filter(|name| !made(name)).collect()
}

fn decoded(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first == b'%' {
            let hex = std::str::from_utf8(&tail[..2]).unwrap();
            bytes.push(u8::from_str_radix(hex, 16).unwrap());
            rest = &tail[2..];
        } else {
            bytes.push(first);
            rest = tail;
        }
    }
    String::from_utf8(bytes).unwrap()
}

/// The relative addresses of all pages that no file of the site has.
fn dead_links(site: &Path) -> BTreeSet<String> {
    let all = files(site);
    let names: BTreeSet<&str> = all.iter().map(|(name, _)| name.as_str()).collect();
    let mut dead = BTreeSet::new();
    for (page, html) in all.iter().filter(|(name, _)| name.ends_with(".html")) {
        for attribute in [" href=\"", " src=\""] {
            for part in html.split(attribute).skip(1) {
                let href = part.split('"').next().unwrap();
                let path = href.split(['#', '?']).next().unwrap();
                if path.is_empty() || href.contains(':') {
                    continue;
                }
                let mut at: Vec<&str> = page.split('/').collect();
                at.pop();
                for step in path.split('/') {
                    match step {
                        ".." => assert!(at.pop().is_some(), "{page}: {href}"),
                        "." => {}
                        step => at.push(step),
                    }
                }
                if !names.contains(decoded(&at.join("/")).as_str()) {
                    dead.insert(href.to_string());
                }
            }
        }
    }
    dead
}

fn assert_no_dead_links(site: &Path) {
    assert_eq!(dead_links(site), BTreeSet::new());
}

const GROUPS: &str = "[[site.nav]]\ntitle = \"Zebra guides\"\nfolder = \"vault\"\ntab = true\n\
[[site.nav]]\ntitle = \"Open\"\nfolder = \"open\"\ntab = true\n\
[[site.nav]]\ntitle = \"Zebra list\"\nitems = [\"list/a\"]\ntab = true\n";

#[test]
fn a_group_of_only_gated_pages_is_in_no_file() {
    let pages = [
        ("vault/a.md", "# H\n"),
        ("list/a.md", "# L\n"),
        ("open/a.md", "---\naudience: public\n---\n# O\n"),
    ];
    let start = ("README.md", "---\naudience: public\n---\n# Start\n");
    // Without a start page there are cards. With one, it is no page of the group without a folder.
    for with_start in [false, true] {
        let mut pages = pages.to_vec();
        pages.extend(with_start.then_some(start));
        let dir = project(&format!("{LEVELS}{GROUPS}"), &pages);
        build(&dir, &["--audience", "public", "--out", "public"]);
        let site = dir.join("public");
        for (name, text) in files(&site) {
            for secret in ["Zebra", "vault", "list/a"] {
                assert!(!text.contains(secret), "{name} has {secret}");
            }
        }
        let home = fs::read_to_string(site.join("index.html")).unwrap();
        assert!(home.contains("href=\"open/index.html\">Open</a>"), "{home}");
        assert_eq!(home.contains("da-card"), !with_start, "{home}");
        assert_no_dead_links(&site);

        build(&dir, &["--audience", "internal", "--out", "internal"]);
        let site = dir.join("internal");
        let home = fs::read_to_string(site.join("index.html")).unwrap();
        assert!(home.contains("Zebra guides") && home.contains("Zebra list"));
        assert_no_dead_links(&site);
    }
}

#[test]
fn each_group_opens_a_page_of_the_site() {
    let group = |title: &str, rest: &str| {
        format!("[[site.nav]]\ntitle = \"{title}\"\ntab = true\n{rest}\n")
    };
    let config = [
        group("Items", "items = [\"gone\", \"list/b\", \"list/a\"]"),
        group("Deep", "folder = \"deep\""),
        group("Quiet", "folder = \"quiet\""),
        group("Mixed", "folder = \"nothing\"\nitems = [\"list/a\"]"),
        group("Empty", "folder = \"nothing\""),
    ]
    .concat();
    let dir = project(
        &config,
        &[
            ("list/a.md", "# A\n"),
            ("list/b.md", "# B\n"),
            ("deep/one/two/a.md", "# Deep\n"),
            ("quiet/a.md", "---\nnav: false\n---\n# Quiet page\n"),
        ],
    );
    build(&dir, &["--out", "out"]);
    let site = dir.join("out");
    assert_no_dead_links(&site);
    let targets = [
        ("Items", "list/b.html"),
        ("Deep", "deep/index.html"),
        ("Quiet", "quiet/index.html"),
        ("Mixed", "list/a.html"),
    ];
    let home = fs::read_to_string(site.join("index.html")).unwrap();
    let deep = fs::read_to_string(site.join("deep/one/two/a.html")).unwrap();
    for (title, target) in targets {
        let card = format!("<a class=\"da-card\" href=\"{target}\"><h3>{title}</h3>");
        assert!(home.contains(&card), "{card}\n{home}");
        assert!(home.contains(&format!("href=\"{target}\">{title}</a>")));
        let tab = format!("href=\"../../../{target}\">{title}</a>");
        assert!(deep.contains(&tab), "{tab}\n{deep}");
    }
    assert!(!home.contains("Empty"), "{home}");
}

#[test]
fn each_form_of_link_has_its_file_in_the_site() {
    let text = "# M\n\n![1](img/plain.png) ![2](<img/a b.png>) ![3](img/c%20d.png) \
![4](img/titled.png \"a title\") ![5][r] ![6](img/par(1).png) ![7](img/üm.png) \
[![8](img/inner.png)](img/outer.png) [9](files/pack.zip#part) ![10](img/query.svg?v=2) \
![11](img/100%25#x.png) ![12](img/hash%23.png)\n\n\
<img src=\"img/raw.png\"> <a href='img/raw&amp;link.png'>x</a> <a href=img/bare.png>x</a>\n\n\
<div>\n<img alt=\"x\"\n  src=\"img/block.png\">\n</div>\n\n\
> ![13](img/quote.png)\n\n| t |\n|---|\n| ![14](img/table.png) |\n\n\
[^1]: ![15](img/note.png)\n\nx[^1] <user@example.com> [m](mailto:a@b.c) [w](https://example.com/a.png)\n\n\
[r]: img/ref.png\n";
    let linked = [
        "files/pack.zip",
        "img/100%",
        "img/a b.png",
        "img/bare.png",
        "img/block.png",
        "img/c d.png",
        "img/hash#.png",
        "img/inner.png",
        "img/note.png",
        "img/outer.png",
        "img/par(1).png",
        "img/plain.png",
        "img/query.svg",
        "img/quote.png",
        "img/raw&link.png",
        "img/raw.png",
        "img/ref.png",
        "img/table.png",
        "img/titled.png",
        "img/üm.png",
    ];
    // The start page and the page of a folder are shown at two addresses each.
    let home = "home = \"g/README\"\n";
    let mut graph = vec![("g/README.md".to_string(), text)];
    graph.extend(linked.iter().map(|f| (format!("g/{f}"), "x")));
    let graph: Vec<_> = graph.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let dir = project(&format!("[site]\n{home}"), &graph);
    let warnings = build(&dir, &["--out", "out"]);
    assert!(!warnings.contains("warn"), "{warnings}");
    let site = dir.join("out");
    let want: Vec<String> = linked.iter().map(|f| format!("g/{f}")).collect();
    assert_eq!(copied(&site), want);
    assert_no_dead_links(&site);
    let manifest = fs::read_to_string(site.join(".docatlas-files.json")).unwrap();
    let manifest: Vec<String> = serde_json::from_str(&manifest).unwrap();
    assert!(want.iter().all(|f| manifest.contains(f)), "{manifest:?}");
    for (name, html) in files(&site) {
        assert!(!html.contains("docatlas-ready"), "{name}");
    }
    let page = fs::read_to_string(site.join("g/README.html")).unwrap();
    for kept in [
        "href=\"files/pack.zip#part\"",
        "src=\"img/query.svg?v=2\"",
        "href=\"mailto:user@example.com\"",
        "href=\"https://example.com/a.png\"",
    ] {
        assert!(page.contains(kept), "{kept}\n{page}");
    }

    // A file that no page links any more goes.
    fs::write(dir.join("graph/g/README.md"), "# M\n").unwrap();
    build(&dir, &["--out", "out"]);
    assert_eq!(copied(&site), Vec::<String>::new());
}

#[test]
fn only_what_a_page_links_is_copied() {
    let page = "---\naudience: public\n---\n# P ![x](img/heading.png)\n\n\
`![x](img/code.png)` ``<img src=\"img/code.png\">``\n\n\
```\n![x](img/code.png)\n```\n\n    ![x](img/code.png)\n\n\
<!-- ![x](img/comment.png) <img src=\"img/comment.png\"> -->\n\n\
![alt ![x](img/alt.png)](img/shown.png)\n\n\
[a](../outside.txt) [b](Other.MD) [b](other.md?raw) [c](b.md) [d](sub/)\n";
    let dir = project(
        LEVELS,
        &[
            ("a.md", page),
            ("b.md", "---\naudience: public\n---\n# B\n"),
            // A file with the address of a page: the link to b.md does not name it.
            ("b.html", "not the page"),
            ("other.md", "---\naudience: public\n---\n# Other\n"),
            ("secret.md", "# S\n\n![x](img/gated.png)\n"),
            ("outside.txt", "the wrong file"),
            ("img/heading.png", "x"),
            ("img/code.png", "x"),
            ("img/comment.png", "x"),
            ("img/alt.png", "x"),
            ("img/shown.png", "x"),
            ("img/gated.png", "x"),
            ("sub/file.txt", "x"),
        ],
    );
    fs::write(dir.join("outside.txt"), "outside").unwrap();
    let warnings = build(&dir, &["--audience", "public", "--out", "out"]);
    let site = dir.join("out");
    assert_eq!(copied(&site), ["img/shown.png"]);
    let b = fs::read_to_string(site.join("b.html")).unwrap();
    assert!(b.contains("<h1"), "{b}");
    let a = fs::read_to_string(site.join("a.html")).unwrap();
    assert!(a.contains("<code>../outside.txt</code>"), "{a}");
    assert!(!warnings.contains("missing file: a -> ../"), "{warnings}");
    assert!(!warnings.contains("-> sub"), "{warnings}");
}

#[test]
fn a_missing_file_gives_one_warning() {
    let start = "---\naudience: public\n---\n# Start\n\n\
![x](img/missing.png) ![x](img/missing.png \"again\")\n\n<img src=\"img/raw-gone.png\">\n\n\
[z](img/gone.zip#a) [up](../above.zip) [web](https://example.com/web.png) [w](//example.com/w.png) \
[root](/root.png) [here](#start) [f](folder/) [p](g/index.html) [p](g/README.html) [m](mailto:a@b.c) \
<me@example.com> `[c](code.png)` [s](zebra.html) [s](zebra)\n";
    let dir = project(
        &format!(
            "{LEVELS}[[output]]\nname = \"a\"\naudience = \"public\"\nout = \"a\"\n\
             [[output]]\nname = \"b\"\naudience = \"public\"\nout = \"b\"\n"
        ),
        &[
            ("README.md", start),
            (
                "g/README.md",
                "---\naudience: public\n---\n# G\n\n![x](../img/side.png)\n",
            ),
            ("folder/a.txt", "x"),
            ("zebra.md", "# Z\n\n![x](img/zebra.png)\n"),
        ],
    );
    let warnings = build(&dir, &[]);
    let missing: Vec<&str> = warnings
        .lines()
        .filter_map(|l| l.strip_prefix("warn: link to a missing file: "))
        .collect();
    assert_eq!(
        missing,
        [
            "README -> ../above.zip",
            "README -> img/gone.zip",
            "README -> img/missing.png",
            "README -> img/raw-gone.png",
            "g/README -> ../img/side.png",
        ],
        "{warnings}"
    );
    assert!(!warnings.contains("zebra"), "{warnings}");
    assert_eq!(copied(&dir.join("a")), Vec::<String>::new());
}

#[test]
fn a_note_of_an_api_page_brings_its_file() {
    let page = "---\nsymbol: Demo::File\nkind: class\nmodule: core\n---\n\n# Demo::File\n\n\
<!-- BEGIN HUMAN: Demo::File -->\n![x](img/note.png \"t\") [y](gone.zip)\n<!-- END HUMAN: Demo::File -->\n";
    let dir = project("", &[("api/File.md", page), ("api/img/note.png", "x")]);
    let warnings = build(&dir, &["--out", "out", "--version", "1.0.0"]);
    assert_eq!(
        warnings
            .matches("missing file: api/File -> gone.zip")
            .count(),
        1,
        "{warnings}"
    );
    assert!(dir.join("out/1.0.0/api/img/note.png").is_file());
}
