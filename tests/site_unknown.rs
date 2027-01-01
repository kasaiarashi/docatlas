//! API pages: text of a person that the layout does not know, and the links of "On this page".

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp(name: &str) -> PathBuf {
    let base = std::env::var_os("TEMP").map_or_else(std::env::temp_dir, PathBuf::from);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = base.join(format!(
        "docatlas-unknown-{}-{nanos}-{name}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Builds and returns the warnings.
fn build(args: &[&str]) -> String {
    let run = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .arg("build")
        .args(args)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(run.status.success(), "{errors}");
    errors
}

const PAGE: &str = r#"---
symbol: A
kind: class
module: Core
header: a.h
audience: public
---

# A

<!-- BEGIN GENERATED: signature -->
```cpp
class A;
```
<!-- END GENERATED: signature -->

<!-- BEGIN HUMAN: A -->
<!-- END HUMAN: A -->

## Members

<!-- BEGIN GENERATED: members -->
### A::Shown()

```cpp
void Shown();
```

### A::Zebra()

```cpp
void Zebra();
```
<!-- END GENERATED: members -->

## Member Documentation

### A::Shown()

<!-- BEGIN HUMAN: A::Shown() -->
Note of Shown.
<!-- END HUMAN: A::Shown() -->

Text between the members.

### A::Zebra()

<!-- BEGIN HUMAN: A::Zebra() -->
Secret zebra note.
<!-- END HUMAN: A::Zebra() -->

Loose zebra words.

## My own chapter

Hello tail.

### Members of the team

The team.

## Member Documentation rules

The rules.

## Orphaned Symbols

### A::Old()

<!-- BEGIN HUMAN: A::Old() -->
## Heading in an orphan
Orphan words.
<!-- END HUMAN: A::Old() -->

## After the orphans

Last words.
"#;

const STRAY: &str = "---\nsymbol: B\nkind: class\naudience: public\n---\n\n# B\n\n<!-- BEGIN GENERATED: signature -->\n```cpp\nclass B;\n```\n<!-- END GENERATED: signature -->\n\n# Stray heading only\n";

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

fn project() -> PathBuf {
    let dir = temp("project");
    let api = dir.join("graph/api");
    fs::create_dir_all(&api).unwrap();
    fs::write(api.join("A.md"), PAGE).unwrap();
    fs::write(api.join("B.md"), STRAY).unwrap();
    fs::write(
        dir.join("docatlas.toml"),
        "[project]\nname = \"T\"\n[graph]\nroot = \"graph\"\n[pages]\nout = \"graph/api\"\n[index]\nout = \"symbols.json\"\n[audience]\nlevels = [\"public\", \"internal\"]\ndefault = \"public\"\n",
    )
    .unwrap();
    let index = format!(
        r#"{{"schema_version":1,"generator":"docatlas","files":[{{"path":"a.h","language":"cpp","module":"Core"}}],"symbols":[{{{},"members":[{{{}}},{{{}}}]}},{{{}}}]}}"#,
        symbol("A", "public"),
        symbol("A::Shown()", "public"),
        symbol("A::Zebra()", "internal"),
        symbol("B", "public"),
    );
    fs::write(dir.join("symbols.json"), index).unwrap();
    dir
}

fn build_level(dir: &Path, level: &str) -> (PathBuf, String) {
    let out = dir.join(level);
    let warnings = build(&[
        "--config",
        &dir.join("docatlas.toml").to_string_lossy(),
        "--root",
        &dir.join("graph").to_string_lossy(),
        "--audience",
        level,
        "--out",
        &out.to_string_lossy(),
    ]);
    (out, warnings)
}

fn unknown_part(html: &str) -> &str {
    let from = html
        .find("<section class=\"da-api-unknown\">")
        .expect("no section for unknown text");
    &html[from..]
}

/// Each link of "On this page" has its id on the page, and no text is listed twice.
fn check_toc(html: &str, page: &str) {
    let Some((_, toc)) = html.split_once("<nav class=\"da-toc\"") else {
        return;
    };
    let toc = toc.split("</nav>").next().unwrap();
    let mut seen = Vec::new();
    for item in toc.split("<a href=\"#").skip(1) {
        let (slug, rest) = item.split_once("\">").unwrap();
        let text = rest.split("</a>").next().unwrap();
        assert!(
            html.contains(&format!(" id=\"{slug}\"")),
            "{page}: dead link #{slug}"
        );
        // Two chapters of a guide can have one name, and a member stands once.
        assert!(
            !page.contains("api") || !seen.contains(&text),
            "{page}: {text} is listed twice"
        );
        seen.push(text);
    }
}

#[test]
fn text_that_the_layout_does_not_know_is_shown_at_the_end() {
    let dir = project();
    let (out, warnings) = build_level(&dir, "internal");
    let a = fs::read_to_string(out.join("api/A.html")).unwrap();
    let shown = unknown_part(&a);
    let mut from = 0;
    for text in [
        "Text between the members.",
        "Loose zebra words.",
        "My own chapter</h2>",
        "Hello tail.",
        "Members of the team</h3>",
        "The team.",
        "Member Documentation rules</h2>",
        "The rules.",
        "After the orphans</h2>",
        "Last words.",
    ] {
        from += shown[from..]
            .find(text)
            .unwrap_or_else(|| panic!("missing or out of order: {text}\n{shown}"));
    }
    for slug in [
        "my-own-chapter",
        "members-of-the-team",
        "member-documentation-rules",
        "after-the-orphans",
    ] {
        assert!(shown.contains(&format!("id=\"{slug}\"")), "{slug}: {shown}");
    }
    assert!(!a.contains("Orphan words") && !a.contains("Heading in an orphan"));
    assert!(!a.contains("<h1></h1>"));
    assert!(warnings.contains("unknown content in API page api/A"));
    assert!(!warnings.contains("heading level mismatch"), "{warnings}");
    check_toc(&a, "api/A");

    let b = fs::read_to_string(out.join("api/B.html")).unwrap();
    assert!(
        unknown_part(&b).contains("id=\"stray-heading-only\""),
        "{b}"
    );
    assert!(warnings.contains("unknown content in API page api/B"));
    check_toc(&b, "api/B");
}

fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn a_public_build_shows_nothing_of_a_gated_member() {
    let dir = project();
    let (out, warnings) = build_level(&dir, "public");
    let a = fs::read_to_string(out.join("api/A.html")).unwrap();
    let shown = unknown_part(&a);
    for text in [
        "Text between the members.",
        "Hello tail.",
        "The team.",
        "The rules.",
        "Last words.",
    ] {
        assert!(shown.contains(text), "{text}: {shown}");
    }
    let mut files = Vec::new();
    all_files(&out, &mut files);
    for file in files {
        let text = String::from_utf8_lossy(&fs::read(&file).unwrap()).to_lowercase();
        assert!(!text.contains("zebra"), "{}", file.display());
        assert!(!text.contains("orphan words"), "{}", file.display());
    }
    assert!(!warnings.to_lowercase().contains("zebra"), "{warnings}");
    check_toc(&a, "api/A");
}

#[test]
fn each_link_of_on_this_page_has_its_id_on_the_fixture_site() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let out = temp("fixture");
    build(&[
        "--config",
        &fixtures.join("docatlas.toml").to_string_lossy(),
        "--root",
        &fixtures.join("graph").to_string_lossy(),
        "--out",
        &out.to_string_lossy(),
    ]);
    let mut files = Vec::new();
    all_files(&out, &mut files);
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "html"))
    {
        let html = fs::read_to_string(file).unwrap();
        check_toc(&html, &file.display().to_string());
    }
}
