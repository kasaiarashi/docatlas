//! Awkward text beside gated members and orphaned symbols: what gets into the page, the search
//! data and the warnings of a build. Lane `site`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp() -> PathBuf {
    let base = std::env::var_os("TEMP").map_or_else(std::env::temp_dir, PathBuf::from);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base.join(format!(
        "docatlas-site-gate-{}-{nanos}-{seq}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn symbol(id: &str, audience: &str) -> String {
    let name = id.rsplit("::").next().unwrap().trim_end_matches("()");
    let kind = if id.contains("::") {
        "function"
    } else {
        "class"
    };
    format!(
        r#""id":"{id}","kind":"{kind}","name":"{name}","qualified_name":"{}","language":"cpp","module":"Core","header":"a.h","source":{{"file":"a.h","line":1}},"signature":"void {name}();","comment":"","audience":"{audience}","access":"public""#,
        id.trim_end_matches("()")
    )
}

/// A page with the public member `A::Shown()` and the internal member `A::Zebra()`. `shown` stands
/// behind the note of the first, and `gated` behind the note of the second.
fn page(shown_comment: &str, shown: &str, note: &str, gated: &str) -> String {
    format!(
        "---\nsymbol: A\nkind: class\nmodule: Core\nheader: a.h\naudience: public\n---\n\n# A\n\n\
<!-- BEGIN GENERATED: signature -->\n```cpp\nclass A;\n```\n<!-- END GENERATED: signature -->\n\n\
<!-- BEGIN HUMAN: A -->\n<!-- END HUMAN: A -->\n\n\
## Members\n\n<!-- BEGIN GENERATED: members -->\n\
### A::Shown()\n\n```cpp\nvoid Shown();\n```\n{shown_comment}\n\
### A::Zebra()\n\n```cpp\nvoid Zebra();\n```\n<!-- END GENERATED: members -->\n\n\
## Member Documentation\n\n\
### A::Shown()\n\n<!-- BEGIN HUMAN: A::Shown() -->\nNote of Shown.\n<!-- END HUMAN: A::Shown() -->\n{shown}\n\n\
### A::Zebra()\n\n<!-- BEGIN HUMAN: A::Zebra() -->\n{note}\n<!-- END HUMAN: A::Zebra() -->\n{gated}\n"
    )
}

struct Site {
    page: String,
    search: String,
    /// All files and the warnings, in lower case.
    all: String,
    warnings: String,
}

fn all_text(dir: &Path, out: &mut String) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all_text(&path, out);
        } else {
            out.push_str(&String::from_utf8_lossy(&fs::read(&path).unwrap()));
        }
    }
}

fn run(config: &Path, graph: &Path, out: &Path, level: Option<&str>) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_docatlas"));
    command.env_remove("DOCATLAS_ROOT").arg("build");
    command.arg("--config").arg(config);
    command.arg("--root").arg(graph).arg("--out").arg(out);
    if let Some(level) = level {
        command.args(["--audience", level]);
    }
    let run = command.output().unwrap();
    let warnings = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(run.status.success(), "{warnings}");
    warnings
}

fn build(text: &str, level: &str) -> Site {
    let dir = temp();
    fs::create_dir_all(dir.join("graph/api")).unwrap();
    fs::write(dir.join("graph/api/A.md"), text).unwrap();
    let config = dir.join("docatlas.toml");
    fs::write(
        &config,
        "[project]\nname = \"T\"\n[graph]\nroot = \"graph\"\n[pages]\nout = \"graph/api\"\n[index]\nout = \"symbols.json\"\n[audience]\nlevels = [\"public\", \"internal\"]\ndefault = \"public\"\n",
    )
    .unwrap();
    let index = format!(
        r#"{{"schema_version":1,"generator":"docatlas","files":[{{"path":"a.h","language":"cpp","module":"Core"}}],"symbols":[{{{},"members":[{{{}}},{{{}}}]}}]}}"#,
        symbol("A", "public"),
        symbol("A::Shown()", "public"),
        symbol("A::Zebra()", "internal"),
    );
    fs::write(dir.join("symbols.json"), index).unwrap();
    let out = dir.join("site");
    let warnings = run(&config, &dir.join("graph"), &out, Some(level));
    let mut all = String::new();
    all_text(&out, &mut all);
    all.push_str(&warnings);
    check_slugs(&out);
    let site = Site {
        page: fs::read_to_string(out.join("api/A.html")).unwrap(),
        search: fs::read_to_string(out.join("_docatlas/search/docs/0.js")).unwrap(),
        all: all.to_lowercase(),
        warnings,
    };
    fs::remove_dir_all(&dir).unwrap();
    site
}

fn load(path: &Path) -> serde_json::Value {
    let text = fs::read_to_string(path).unwrap();
    let from = text.find(',').unwrap() + 1;
    serde_json::from_str(&text[from..text.rfind(')').unwrap()]).unwrap()
}

/// Each result opens an id of its page. An empty slug is the page itself.
fn check_slugs(site: &Path) {
    let search = site.join("_docatlas/search");
    let meta = load(&search.join("meta.js"));
    let mut rows = Vec::new();
    for n in 0..meta["sections"].as_u64().unwrap().div_ceil(128) {
        let chunk = load(&search.join(format!("docs/{n}.js")));
        rows.extend(chunk.as_array().unwrap().iter().cloned());
    }
    let mut rows = rows.iter();
    for page in meta["pages"].as_array().unwrap() {
        let id = page[0].as_str().unwrap();
        let html = fs::read_to_string(site.join(format!("{id}.html"))).unwrap();
        let ids: BTreeSet<&str> = html
            .split(" id=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap())
            .collect();
        for row in rows.by_ref().take(page[4].as_u64().unwrap() as usize) {
            let slug = row[0].as_str().unwrap();
            assert!(
                slug.is_empty() || ids.contains(slug),
                "{id} has no #{slug}: {row}"
            );
        }
    }
    assert!(rows.next().is_none());
}

const TAIL: &str = "\n\n## Tail chapter\n\nTailword.\n";

/// Text that has a heading line which is no heading. Each has the word "zebra" only.
const AWKWARD: &[(&str, &str)] = &[
    ("comment", "<!--\n# zebra a\nzebra b\n-->"),
    (
        "comment with empty lines",
        "<!--\n\n## zebra a\n\nzebra b\n-->",
    ),
    (
        "comment behind text",
        "zebra a <!-- zebra\n# zebra b\nzebra c -->",
    ),
    ("closed fence", "```sh\n# zebra a\nzebra b\n```"),
    ("raw HTML", "<pre>\n# zebra a\n\n# zebra b\n</pre>"),
    ("element", "<details>\n\n# zebra a\n\nzebra b\n\n</details>"),
    ("underlined", "zebra a\n=======\nzebra b"),
    (
        "public member in a comment",
        "<!--\n### A::Shown()\nzebra a\n-->\nzebra b",
    ),
    (
        "public member in raw HTML",
        "<pre>\n### A::Shown()\nzebra a\n</pre>\nzebra b",
    ),
    ("quote and list", "> # zebra a\n\n- zebra\n\n  # zebra b"),
];

/// The same without an end: nothing behind it can be told apart.
const OPEN: &[(&str, &str)] = &[
    ("fence", "```sh\n# zebra a\nzebra b"),
    (
        "fence with orphans",
        "```sh\n## Orphaned Symbols\n# zebra a\nzebra b",
    ),
    (
        "fence with a public member",
        "```sh\n### A::Shown()\n# zebra a\nzebra b",
    ),
    ("comment", "<!--\n# zebra a\nzebra b"),
    ("comment behind text", "zebra <!-- a\n# zebra b"),
    ("raw HTML", "<pre>\n# zebra a\nzebra b"),
];

fn in_orphans(text: &str) -> String {
    format!(
        "\n## Orphaned Symbols\n\n### A::Old()\n\n<!-- BEGIN HUMAN: A::Old() -->\nzebra old\n<!-- END HUMAN: A::Old() -->\n\n{text}"
    )
}

#[test]
fn a_hidden_part_ends_only_at_a_real_heading() {
    for (name, text) in AWKWARD {
        for text in [text.to_string(), in_orphans(text)] {
            let site = build(
                &page("", "", "zebra note", &format!("{text}{TAIL}")),
                "public",
            );
            assert!(!site.all.contains("zebra"), "{name}: {}", site.page);
            assert!(site.page.contains("Tailword."), "{name}: {}", site.page);
            assert!(site.search.contains("Tailword."), "{name}: {}", site.search);
        }
    }
    for (name, text) in OPEN {
        for text in [text.to_string(), in_orphans(text)] {
            let site = build(&page("", "", "zebra note", &text), "public");
            assert!(!site.all.contains("zebra"), "{name}: {}", site.page);
        }
    }
}

#[test]
fn the_orphans_are_hidden_by_the_same_rule_at_the_last_level() {
    for (name, text) in AWKWARD {
        let text = in_orphans(&text.replace("zebra", "ghost"));
        let site = build(&page("", "", "", &format!("{text}{TAIL}")), "internal");
        assert!(!site.all.contains("ghost"), "{name}: {}", site.page);
        assert!(!site.all.contains("zebra old"), "{name}: {}", site.page);
        assert!(site.page.contains("Tailword."), "{name}: {}", site.page);
    }
    for (name, text) in OPEN {
        let text = in_orphans(&text.replace("zebra", "ghost"));
        let site = build(&page("", "", "", &text), "internal");
        assert!(!site.all.contains("ghost"), "{name}: {}", site.page);
    }
}

#[test]
fn an_open_fence_does_not_hide_the_member_behind_it() {
    let text = page("", "", "zebra", "```\n# zebra")
        .replace("### A::Shown()\n\n<!--", "### A::Other()\n\n<!--")
        .replace("HUMAN: A::Shown()", "HUMAN: A::Other()")
        + "\n### A::Shown()\n\n<!-- BEGIN HUMAN: A::Shown() -->\nLate note.\n<!-- END HUMAN: A::Shown() -->\n";
    let site = build(&text, "public");
    assert!(!site.all.contains("zebra"), "{}", site.page);
    assert!(site.page.contains("Late note."), "{}", site.page);
}

#[test]
fn a_stray_fence_in_a_source_comment_does_not_show_a_gated_member() {
    let site = build(&page("```\nstray", "", "zebra", ""), "public");
    assert!(!site.all.contains("zebra"), "{}", site.page);
}

#[test]
fn a_comment_with_a_layout_line_hides_nothing_behind_it() {
    for line in ["## Orphaned Symbols", "## Members", "### A::Zebra()"] {
        for comment in [
            format!("<!--\n{line}\nremark\n-->"),
            format!("Word <!-- x\n{line}\nremark -->"),
        ] {
            let text = page("", &format!("{comment}\nBehindword."), "", TAIL);
            for level in ["public", "internal"] {
                let site = build(&text, level);
                assert!(site.page.contains("Behindword."), "{level}: {}", site.page);
                assert!(site.page.contains("Tailword."), "{level}: {}", site.page);
                assert!(!site.all.contains("remark"), "{level}: {}", site.page);
            }
        }
    }
}

#[test]
fn text_below_the_headings_of_notes_and_behind_the_members_is_found() {
    let note = "Zebraword.\n\n### Zebra usage\n\nZebrabeta.\n\n#### Deep\n\nZebragamma.";
    let shown = "Loosedelta.";
    let text = page("", shown, note, TAIL)
        .replace("Note of Shown.", "Note of Shown.\n\n### Usage\n\nUsageword.")
        .replace("## Member Documentation\n", "## Member Documentation\n\nIntroword.\n")
        + "\n### Below\n\nBelowword.\n\n## Orphaned Symbols\n\n### A::Old()\n\n<!-- BEGIN HUMAN: A::Old() -->\nGhostword.\n<!-- END HUMAN: A::Old() -->\n";
    let site = build(&text, "internal");
    for row in [
        r#"["usage","Usage","Usageword. Loosedelta."]"#,
        r#"["a-zebra","A::Zebra()","void Zebra(); Zebraword."]"#,
        r#"["zebra-usage","Zebra usage","Zebrabeta."]"#,
        r#"["deep","Deep","Zebragamma."]"#,
        r#"["","Member Documentation","Introword."]"#,
        r#"["tail-chapter","Tail chapter","Tailword."]"#,
        r#"["below","Below","Belowword."]"#,
    ] {
        assert!(site.search.contains(row), "{row}: {}", site.search);
    }
    assert!(!site.all.contains("ghostword"));

    let site = build(&text, "public");
    for word in ["Usageword.", "Loosedelta.", "Tailword.", "Belowword."] {
        assert!(site.search.contains(word), "{word}: {}", site.search);
    }
    for word in ["zebra", "ghostword", "deep"] {
        assert!(!site.search.to_lowercase().contains(word), "{word}");
    }
}

#[test]
fn a_note_with_an_unknown_id_is_shown_or_left_out_with_a_warning() {
    let typo = "<!-- BEGIN HUMAN: A::Typo() -->\n## Lost heading\n\nLostword.\n<!-- END HUMAN: A::Typo() -->";
    for text in [
        page("", "", "", &format!("{TAIL}\n{typo}\n\nBehindword.\n")),
        page("", &format!("\n### A::Typo()\n\n{typo}"), "", TAIL),
    ] {
        let site = build(&text, "internal");
        let shown = &site.page[site.page.find("da-api-unknown").unwrap()..];
        assert!(shown.contains("Lostword."), "{shown}");
        assert!(shown.contains("id=\"lost-heading\""), "{shown}");
        assert!(!shown.contains("HUMAN"), "{shown}");
        assert!(site.search.contains("Lostword."), "{}", site.search);
        assert!(site.warnings.contains("unknown content in API page api/A"));

        let site = build(&text, "public");
        for word in ["a::typo", "a-typo", "lost"] {
            assert!(!site.all.contains(word), "{word}: {}", site.page);
        }
        assert!(site.page.contains("Tailword."));
        assert!(
            site.warnings.contains("A.md: a note is left out"),
            "{}",
            site.warnings
        );
    }
    // In the orphans it is no mistake.
    let site = build(&page("", "", "", &in_orphans("")), "public");
    assert!(!site.warnings.contains("left out"), "{}", site.warnings);
}

#[test]
fn a_second_note_of_a_member_is_not_lost() {
    let again = "<!-- BEGIN HUMAN: A::Shown() -->\nAgainword.\n<!-- END HUMAN: A::Shown() -->";
    let site = build(&page("", "", "", &format!("{TAIL}\n{again}\n")), "internal");
    assert!(site.page.contains("Againword."), "{}", site.page);
    assert!(site.warnings.contains("unknown content in API page api/A"));
}

#[test]
fn each_search_slug_of_the_fixture_sites_is_an_id_of_its_page() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (dir, level) in [
        (fixtures.clone(), None),
        (fixtures.clone(), Some("public")),
        (fixtures.join("site-lang"), None),
    ] {
        let out = temp();
        run(&dir.join("docatlas.toml"), &dir.join("graph"), &out, level);
        check_slugs(&out);
        fs::remove_dir_all(&out).unwrap();
    }
}
