#![cfg(feature = "lang-cpp")]
//! What a build system needs: diagnostics, `--prune`, `--check`, audiences, small pages, archives
//! and the local server.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const CONFIG: &str = r#"
[project]
name = "Demo"

[[source]]
language = "cpp"
root = "include"

[audience]
levels = ["public", "internal"]
default = "internal"

[audience.macros]
public = ["LIB_PUBLIC"]

[[output]]
name = "public"
audience = "public"
out = "site/public"
"#;

struct Project(PathBuf);

impl Project {
    fn new(config: &str, header: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "docatlas-buildsys-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let project = Project(dir);
        project.write("docatlas.toml", config);
        project.write("include/lib.h", header);
        project.write("docs/README.md", "---\naudience: public\n---\n# Demo\n");
        project
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn has(&self, file: &str) -> bool {
        self.0.join(file).exists()
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_docatlas"))
            .args(args)
            .env_remove("DOCATLAS_ROOT")
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    /// Runs and expects this exit code. Returns stdout and stderr together.
    fn expect(&self, code: i32, args: &[&str]) -> String {
        let out = self.run(args);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(code), "{args:?}\n{text}");
        text
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CLASS: &str = "class LIB_PUBLIC Door {\npublic:\n  void Open(int speed);\n};\n";

#[test]
fn a_declaration_that_cannot_be_read_is_named_and_strict_fails() {
    let header = "class Door {\npublic:\n  LIB_FAST static unsigned int Count();\n  void Open();\n};\nint Broken(int x\n";
    let p = Project::new(CONFIG, header);
    let text = p.expect(0, &["index"]);
    assert!(
        text.contains("warn: include/lib.h:3: syntax error"),
        "{text}"
    );
    assert!(text.contains("unknown macro `LIB_FAST`"), "{text}");
    assert!(text.contains("declaration(s) could not be read"), "{text}");
    assert!(p.read(".docatlas/symbols.json").contains("\"diagnostics\""));
    p.expect(1, &["index", "--strict"]);
    p.expect(1, &["generate", "--strict"]);

    let clean = Project::new(CONFIG, CLASS);
    clean.expect(0, &["index", "--strict"]);
    assert!(!clean
        .read(".docatlas/symbols.json")
        .contains("\"diagnostics\""));
}

#[test]
fn prune_removes_empty_stale_pages_and_keeps_the_written_ones() {
    let header = "/// A.\nvoid Noted(int x);\n/// B.\nvoid Empty(int x);\nvoid Stays();\n";
    let p = Project::new(CONFIG, header);
    p.expect(0, &["generate"]);
    let noted = p
        .read("docs/api/Noted.md")
        .replace("| `x` | |", "| `x` | The value. |");
    p.write("docs/api/Noted.md", &noted);
    p.write("include/lib.h", "void Stays();\n");
    p.expect(0, &["index"]);
    p.expect(2, &["pages", "--prune", "--audience", "public"]);

    let listed = p.expect(0, &["pages"]);
    assert!(listed.contains("2 without a symbol"), "{listed}");
    assert!(p.has("docs/api/Empty.md"));

    let pruned = p.expect(0, &["pages", "--prune"]);
    assert!(pruned.contains("Empty.md (deleted)"), "{pruned}");
    assert!(pruned.contains("Noted.md (kept"), "{pruned}");
    assert!(!p.has("docs/api/Empty.md"));
    let kept = p.read("docs/api/Noted.md");
    assert!(kept.contains("orphan: true\n---\n"), "{kept}");
    assert!(kept.contains("The value."));
    p.expect(0, &["pages", "--prune"]);
    assert_eq!(
        p.read("docs/api/Noted.md"),
        kept,
        "a second prune changed it"
    );

    p.expect(0, &["build", "--audience", "internal", "--out", "all"]);
    assert!(p.has("all/api/Stays.html") && !p.has("all/api/Noted.html"));

    // The symbol comes back: the page is a page again.
    p.write("include/lib.h", header);
    p.expect(0, &["generate"]);
    assert!(!p.read("docs/api/Noted.md").contains("orphan: true"));
}

#[test]
fn check_writes_nothing_and_fails_when_a_page_would_change() {
    let p = Project::new(CONFIG, CLASS);
    p.expect(1, &["generate", "--check"]);
    assert!(!p.has("docs/api") && !p.has(".docatlas") && !p.has("site"));
    p.expect(0, &["generate"]);
    p.expect(0, &["generate", "--check"]);
    p.write("include/lib.h", &CLASS.replace("int speed", "float speed"));
    let before = p.read("docs/api/Door.md");
    let text = p.expect(1, &["generate", "--check"]);
    assert!(text.contains("Door.md"), "{text}");
    assert_eq!(p.read("docs/api/Door.md"), before);
}

/// The rules of docs/design/config.md, "Audience rules".
#[test]
fn the_audience_rules() {
    let header = "class Hidden {\npublic:\n  LIB_PUBLIC void Marked();\n};\nclass LIB_PUBLIC Shown {\npublic:\n  void Member();\n};\n";
    let p = Project::new(CONFIG, header);
    p.write(
        "docs/open.md",
        "---\naudience: public\n---\n# Open\n\n[i](secret.md) [h](api/Hidden.md)\n",
    );
    // No `audience:`: the strict default of an [audience] table, the last level.
    p.write("docs/secret.md", "# Secret\n");
    p.expect(0, &["generate"]);
    // A marked member does not bring the page of an unmarked class into the site.
    assert!(!p.has("site/public/api/Hidden.html"));
    // The mark of a class holds for its members.
    assert!(p.read("site/public/api/Shown.html").contains("Member"));
    assert!(p.has("site/public/open.html") && !p.has("site/public/secret.html"));

    p.expect(0, &["check"]);
    let report = p.expect(1, &["check", "--audience", "public"]);
    assert!(
        report.contains("open (public) -> secret (internal)"),
        "{report}"
    );
    assert!(
        report.contains("open (public) -> api/Hidden (internal)"),
        "{report}"
    );
    assert!(report.contains("2 links above"), "{report}");
    p.expect(0, &["check", "--audience", "internal"]);
    p.expect(1, &["check", "--audience", "nobody"]);
}

#[test]
fn strict_audience_matches_whole_names_and_skips_the_ignored_ones() {
    let header = "void main();\nvoid Hidden();\n";
    let page = |body: &str| format!("---\naudience: public\n---\n# Open\n\n{body}\n");
    let p = Project::new(CONFIG, header);
    p.write(
        "docs/open.md",
        &page("See main.cpp, main-loop, origin/main and src/main.rs."),
    );
    p.expect(0, &["index"]);
    p.expect(0, &["pages"]);
    p.expect(0, &["build", "--strict-audience"]);

    p.write("docs/open.md", &page("The main loop ends."));
    let text = p.expect(1, &["build", "--strict-audience"]);
    assert!(text.contains("names main,"), "{text}");
    p.write(
        "docatlas.toml",
        &CONFIG.replace("[audience]\n", "[audience]\nstrict_ignore = [\"main\"]\n"),
    );
    p.expect(0, &["build", "--strict-audience"]);
    p.write("docs/open.md", &page("Call Hidden."));
    p.expect(1, &["build", "--strict-audience"]);
}

#[test]
fn a_lazy_sidebar_keeps_the_pages_small() {
    let header: String = (0..300)
        .map(|i| format!("class LIB_PUBLIC Type{i} {{}};\n"))
        .collect();
    let config = CONFIG.replace(
        "root = \"include\"",
        "root = \"include\"\nmodule = \"Core\"",
    );
    let p = Project::new(&config, &header);
    p.expect(0, &["generate"]);
    let full = p.read("site/public/api/Type1.html").len();
    p.write(
        "docatlas.toml",
        &format!("{config}\n[site]\nsidebar = \"lazy\"\n"),
    );
    let text = p.expect(0, &["build"]);
    assert!(
        text.contains("size: ") && text.contains("biggest page"),
        "{text}"
    );
    let lazy = p.read("site/public/api/Type1.html");
    assert!(
        lazy.len() < 8_000 && full > 2 * lazy.len(),
        "{} {full}",
        lazy.len()
    );
    assert!(lazy.contains("data-current=\"api/Type1.html\""), "{lazy}");
    assert!(lazy.contains("_docatlas/sidebar-data.js"));
    let data = p.read("site/public/_docatlas/sidebar-data.js");
    assert!(
        data.contains("[\"api/Type99.html\",\"Type99\"]") || data.contains("All symbols of Core")
    );
}

#[test]
fn generate_takes_a_version_an_output_root_and_build_an_archive() {
    let p = Project::new(CONFIG, CLASS);
    p.expect(0, &["generate", "--version", "1.0.0", "--out-root", "out"]);
    assert!(p.has("out/symbols.json") && p.has("out/public/1.0.0/api/Door.html"));
    assert!(!p.has("site") && !p.has(".docatlas"));

    p.expect(
        0,
        &[
            "build",
            "--index",
            "out/symbols.json",
            "--archive",
            "dist/site.zip",
        ],
    );
    let first = fs::read(p.0.join("dist/site.zip")).unwrap();
    p.expect(
        0,
        &[
            "build",
            "--index",
            "out/symbols.json",
            "--archive",
            "dist/site.zip",
        ],
    );
    assert_eq!(fs::read(p.0.join("dist/site.zip")).unwrap(), first);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(first)).unwrap();
    assert!(zip.by_name("api/Door.html").is_ok() && zip.by_name("index.html").is_ok());
    assert!(zip.by_name(".docatlas-files.json").is_err());
    p.expect(
        1,
        &[
            "build",
            "--index",
            "out/symbols.json",
            "--archive",
            "site/public/x.zip",
        ],
    );
}

fn get(address: &str, request: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn serve_site_serves_the_folder_and_ends_with_its_parent() {
    let p = Project::new(CONFIG, CLASS);
    p.write("web/index.html", "<p>hello</p>");
    p.write("secret.txt", "secret");
    // A short process of our own stands for the parent.
    let mut parent = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(["serve-site", "--dir", "web"])
        .current_dir(&p.0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(["serve-site", "--dir", "web", "--port", "0", "--parent-pid"])
        .arg(parent.id().to_string())
        .current_dir(&p.0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut url = String::new();
    BufReader::new(server.stdout.take().unwrap())
        .read_line(&mut url)
        .unwrap();
    let address = url
        .trim()
        .strip_prefix("http://")
        .unwrap()
        .trim_end_matches('/');
    let ask = |method: &str, path: &str, host: &str| {
        get(
            address,
            &format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"),
        )
    };
    let page = ask("GET", "/", address);
    assert!(
        page.starts_with("HTTP/1.1 200") && page.ends_with("<p>hello</p>"),
        "{page}"
    );
    assert!(
        page.contains("Content-Type: text/html; charset=utf-8"),
        "{page}"
    );
    assert!(ask("HEAD", "/index.html", address).ends_with("\r\n\r\n"));
    assert!(ask("GET", "/../secret.txt", address).starts_with("HTTP/1.1 404"));
    assert!(ask("POST", "/", address).starts_with("HTTP/1.1 405"));
    assert!(ask("GET", "/", "example.com").starts_with("HTTP/1.1 403"));

    parent.kill().unwrap();
    parent.wait().unwrap();
    for _ in 0..100 {
        if server.try_wait().unwrap().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    server.kill().unwrap();
    panic!("the server did not end with its parent");
}

#[test]
fn a_missing_folder_is_an_error() {
    let p = Project::new(CONFIG, CLASS);
    assert!(!Path::new(&p.0.join("nothing")).exists());
    p.expect(1, &["serve-site", "--dir", "nothing"]);
}
