//! Integration and golden tests for `docatlas index` (C++ tree-sitter extractor).
//! Owner: lane `extract`.

use std::path::Path;
use std::process::{Command, Output};

#[cfg(feature = "lang-cpp")]
struct TempDir(std::path::PathBuf);

#[cfg(feature = "lang-cpp")]
impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("docatlas-index-test-{tag}-{pid}-{n}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(feature = "lang-cpp")]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn docatlas_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(args)
        .env_remove("DOCATLAS_ROOT")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[cfg(feature = "lang-cpp")]
#[test]
fn core_fixtures_match_golden_json() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--lang",
            "cpp",
            "--root",
            "tests/fixtures/cpp/core",
            "--out",
            "-",
        ],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let actual = String::from_utf8(out.stdout).unwrap();
    let expected = include_str!("fixtures/cpp/core_expected.json").replace("\r\n", "\n");
    assert_eq!(actual, expected);
}

#[cfg(feature = "lang-cpp")]
#[test]
fn engine_suite_twenty_headers_match_golden_json_and_ignore_docatlas_root() {
    // Set DOCATLAS_ROOT to a nonexistent path to confirm config mode ignores it.
    let out = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "index",
            "--config",
            "tests/fixtures/cpp/engine_suite/docatlas.toml",
            "--out",
            "-",
        ])
        .env("DOCATLAS_ROOT", "this/path/does/not/exist")
        .current_dir(manifest_dir())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let actual = String::from_utf8(out.stdout).unwrap();
    let expected = include_str!("fixtures/cpp/engine_suite/expected.json").replace("\r\n", "\n");
    assert_eq!(actual, expected);

    let parsed: serde_json::Value = serde_json::from_str(&actual).unwrap();
    assert_eq!(parsed["files"].as_array().unwrap().len(), 20);
}

#[cfg(feature = "lang-cpp")]
#[test]
fn second_run_produces_identical_bytes() {
    let tmp = TempDir::new("determinism");
    let out1 = tmp.path().join("run1.json");
    let out2 = tmp.path().join("run2.json");

    for out_path in [&out1, &out2] {
        let res = docatlas_in(
            manifest_dir(),
            &[
                "index",
                "--lang",
                "cpp",
                "--root",
                "tests/fixtures/cpp/core",
                "--out",
                out_path.to_str().unwrap(),
            ],
        );
        assert!(
            res.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&res.stderr)
        );
    }

    assert_eq!(std::fs::read(&out1).unwrap(), std::fs::read(&out2).unwrap());
}

#[cfg(feature = "lang-cpp")]
#[test]
fn writes_default_index_out_from_config() {
    let tmp = TempDir::new("default-out");
    let src = tmp.path().join("include");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("Demo.h"),
        "namespace Demo { struct Point { int x; }; }\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("docatlas.toml"),
        "[[source]]\nlanguage = \"cpp\"\nroot = \"include\"\nmodule = \"Demo\"\n",
    )
    .unwrap();

    let res = docatlas_in(tmp.path(), &["index"]);
    assert!(
        res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );

    let out_file = tmp.path().join(".docatlas/symbols.json");
    assert!(out_file.is_file());
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out_file).unwrap()).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["symbols"][0]["qualified_name"], "Demo::Point");
    assert_eq!(json["symbols"][0]["module"], "Demo");
}

#[cfg(not(feature = "lang-cpp"))]
#[test]
fn reports_missing_lang_cpp_feature() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--lang",
            "cpp",
            "--root",
            "tests/fixtures/cpp/core",
            "--out",
            "-",
        ],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("lang-cpp"), "unexpected stderr: {err}");
}

#[test]
fn errors_on_unknown_or_unenabled_language_and_missing_root() {
    let bad_lang = docatlas_in(
        manifest_dir(),
        &["index", "--lang", "cobol", "--root", ".", "--out", "-"],
    );
    assert!(!bad_lang.status.success());
    assert!(String::from_utf8_lossy(&bad_lang.stderr).contains("unsupported language"));

    let unenabled = docatlas_in(
        manifest_dir(),
        &["index", "--lang", "rust", "--root", ".", "--out", "-"],
    );
    assert!(!unenabled.status.success());
    assert!(String::from_utf8_lossy(&unenabled.stderr).contains("lang-rust"));

    #[cfg(feature = "lang-cpp")]
    {
        let missing = docatlas_in(
            manifest_dir(),
            &[
                "index",
                "--lang",
                "cpp",
                "--root",
                "tests/fixtures/cpp/does_not_exist",
                "--out",
                "-",
            ],
        );
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr).contains("does not exist"));
    }
}
