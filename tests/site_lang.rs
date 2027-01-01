//! Multi-language API site tests. Lane `site`.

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
        "docatlas-site-lang-test-{}-{}-{}",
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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site-lang");
    let status = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .env_remove("DOCATLAS_ROOT")
        .args([
            "build",
            "--config",
            &root.join("docatlas.toml").to_string_lossy(),
            "--root",
            &root.join("graph").to_string_lossy(),
            "--index",
            &root.join("symbols.json").to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .status()
        .unwrap();
    assert!(status.success(), "docatlas build failed");
}

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

#[test]
fn multi_language_golden_pages() {
    let out = temp_site();
    run_build(&out);
    let golden_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site-lang/site");
    for name in [
        "api/Atlas.Demo.PagedList_1.html",
        "api/Atlas.Demo.Point.html",
        "api/Shared.Ai.NpcMemory.html",
        "api/Logic.Level01.html",
        "api/_module/Demo.html",
    ] {
        let got = norm(&fs::read_to_string(out.join(name)).unwrap_or_else(|e| {
            panic!("missing built page {name}: {e}");
        }));
        let want = norm(&fs::read_to_string(golden_dir.join(name)).unwrap());
        assert_eq!(got, want, "page {name} differs from golden");
        assert!(
            !got.contains("#include"),
            "{name} must not show a C++ include"
        );
    }
}
