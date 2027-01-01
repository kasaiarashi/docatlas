//! Integration and golden tests for `docatlas index` (C# tree-sitter extractor).
//! Owner: lane `extract`.

use std::path::Path;
use std::process::{Command, Output};

#[cfg(feature = "lang-csharp")]
struct TempDir(std::path::PathBuf);

#[cfg(feature = "lang-csharp")]
impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("docatlas-csharp-test-{tag}-{pid}-{n}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(feature = "lang-csharp")]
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

#[cfg(feature = "lang-csharp")]
#[test]
fn csharp_fixtures_match_golden_json() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--config",
            "tests/fixtures/csharp/docatlas.toml",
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
    let expected = include_str!("fixtures/csharp/expected.json").replace("\r\n", "\n");
    assert_eq!(actual, expected);

    let parsed: serde_json::Value = serde_json::from_str(&actual).unwrap();
    assert!(parsed["files"].as_array().unwrap().len() >= 12);

    // Partial type merged from two files with deduplicated bases in merge order.
    let pipeline = parsed["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "Acme.Partials.Pipeline")
        .expect("partial type Pipeline missing");
    assert_eq!(
        pipeline["bases"],
        serde_json::json!([
            "PipelineBase",
            "IDisposable",
            "IAsyncDisposable",
            "IRunnable"
        ])
    );
    assert_eq!(
        pipeline["signature"],
        "public partial class Pipeline : PipelineBase, IDisposable"
    );
}

#[cfg(feature = "lang-csharp")]
#[test]
fn shuffled_file_order_produces_identical_bytes() {
    let fixtures = manifest_dir().join("tests/fixtures/csharp");
    let src_dir = fixtures.join("src");
    let mut files: Vec<String> = std::fs::read_dir(&src_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_str().unwrap().to_string())
        .filter(|n| n.ends_with(".cs"))
        .collect();
    files.sort();
    assert!(files.len() >= 12);

    let tmp = TempDir::new("shuffle");
    let dst_src = tmp.path().join("src");
    std::fs::create_dir_all(&dst_src).unwrap();
    for f in &files {
        std::fs::copy(src_dir.join(f), dst_src.join(f)).unwrap();
    }

    let make_config = |order: &[String]| -> String {
        let mut toml = String::from(
            "[csharp]\naccess = [\"public\", \"protected\"]\nexclude_namespaces = [\"*.Internal\", \"*Generated\"]\ncomment_skip = [\"Copyright (c)\", \"SPDX-\"]\n\n[audience]\nlevels = [\"public\", \"internal\"]\ndefault = \"public\"\n\n[audience.macros]\npublic = [\"PublicApi\"]\ninternal = [\"InternalApi\", \"EngineOnly*\"]\n\n",
        );
        for f in order {
            toml.push_str(&format!(
                "[[source]]\nlanguage = \"csharp\"\nroot = \"src\"\nmodule = \"Acme\"\ninclude = [\"{f}\"]\n\n"
            ));
        }
        toml
    };

    // Forward order, reversed order, and interleaved order (including partial parts flipped).
    let mut reversed = files.clone();
    reversed.reverse();
    let mut interleaved = Vec::new();
    let mid = files.len() / 2;
    for i in 0..mid {
        interleaved.push(files[files.len() - 1 - i].clone());
        interleaved.push(files[i].clone());
    }
    if files.len() % 2 == 1 {
        interleaved.push(files[mid].clone());
    }

    let mut outputs = Vec::new();
    for (idx, order) in [&files, &reversed, &interleaved].iter().enumerate() {
        let cfg_path = tmp.path().join(format!("order_{idx}.toml"));
        std::fs::write(&cfg_path, make_config(order)).unwrap();
        let res = docatlas_in(
            tmp.path(),
            &[
                "index",
                "--config",
                cfg_path.to_str().unwrap(),
                "--out",
                "-",
            ],
        );
        assert!(
            res.status.success(),
            "order {idx} stderr: {}",
            String::from_utf8_lossy(&res.stderr)
        );
        outputs.push(res.stdout);
    }

    let expected = include_bytes!("fixtures/csharp/expected.json");
    let expected_lf: Vec<u8> = expected.iter().copied().filter(|&b| b != b'\r').collect();
    assert_eq!(outputs[0], expected_lf);
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], outputs[2]);
}

#[cfg(feature = "lang-csharp")]
#[test]
fn damaged_csharp_input_does_not_panic() {
    let tmp = TempDir::new("damaged");
    std::fs::write(
        tmp.path().join("Broken1.cs"),
        "namespace Bad { public class Unclosed {{{ public void M(int x, ;;; ",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("Broken2.cs"),
        "/// <summary>Broken <b>XML &amp;\n[Obsolete(\"unterminated\npublic record R(int A = );\n#if X\npublic class A {\n#else\n}}}}\n#endif\n",
    )
    .unwrap();
    // Include invalid UTF-8 bytes to verify lossy handling without panics.
    std::fs::write(
        tmp.path().join("Broken3.cs"),
        b"namespace Bad;\n// invalid utf8: \xff\xfe\npublic class ValidAfterBadBytes { public int X; }\n",
    )
    .unwrap();

    let out = docatlas_in(
        tmp.path(),
        &["index", "--lang", "csharp", "--root", ".", "--out", "-"],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["schema_version"], 1);
    assert_eq!(parsed["files"].as_array().unwrap().len(), 3);
    assert!(parsed["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["id"] == "Bad.ValidAfterBadBytes"));
}

#[cfg(feature = "lang-csharp")]
#[test]
fn csharp_access_config_includes_internal_when_listed() {
    let tmp = TempDir::new("internal-access");
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("App.cs"),
        "namespace MyApp;\nclass ImplicitInternal { internal int Secret { get; } }\npublic class PublicType { internal void Helper() {} }\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("docatlas.toml"),
        "[[source]]\nlanguage = \"csharp\"\nroot = \"src\"\nmodule = \"MyApp\"\n\n[csharp]\naccess = [\"public\", \"protected\", \"internal\"]\n",
    )
    .unwrap();

    let out = docatlas_in(tmp.path(), &["index", "--out", "-"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let ids: Vec<&str> = parsed["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["MyApp.ImplicitInternal", "MyApp.PublicType"]);
}

#[cfg(not(feature = "lang-csharp"))]
#[test]
fn reports_missing_lang_csharp_feature() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--lang",
            "csharp",
            "--root",
            "tests/fixtures/csharp/src",
            "--out",
            "-",
        ],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("lang-csharp"), "unexpected stderr: {err}");
}
