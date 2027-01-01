//! Integration tests for the external extractor plugin protocol and `docatlas index --plugin`.
//! Contract: docs/design/plugin-protocol.md. Owner: lane `extract`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("docatlas-plugin-test-{tag}-{pid}-{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_python() -> Option<String> {
    for candidate in ["python3", "python"] {
        if let Ok(out) = Command::new(candidate)
            .args(["-c", "import sys; print(sys.version_info[0])"])
            .output()
        {
            if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "3" {
                return Some(candidate.to_string());
            }
        }
    }
    if std::env::var_os("CI").is_some() {
        panic!("python3 or python is required when CI is set");
    }
    eprintln!("skipping plugin integration test: python3/python not found");
    None
}

fn plugin_script(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/plugins")
        .join(name)
        .to_string_lossy()
        .replace('\\', "/")
}

fn docatlas_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(args)
        .env_remove("DOCATLAS_ROOT")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn write_sentinel_index(dir: &Path) -> (PathBuf, String) {
    let sentinel = "{\n  \"schema_version\": 1,\n  \"sentinel\": \"keep-me\"\n}\n".to_string();
    let idx = dir.join(".docatlas/symbols.json");
    fs::create_dir_all(idx.parent().unwrap()).unwrap();
    fs::write(&idx, &sentinel).unwrap();
    (idx, sentinel)
}

fn is_pid_running(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        text.contains(&format!(",\"{pid}\","))
    }
    #[cfg(not(windows))]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
}

#[test]
fn valid_plugin_merges_function_groups_fills_defaults_and_is_deterministic() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("valid");
    let dir = tmp.path();

    fs::create_dir_all(dir.join("src/a")).unwrap();
    fs::create_dir_all(dir.join("src/b")).unwrap();

    fs::write(
        dir.join("src/a/door.demo"),
        "\
import timer.demo
/// Opens the door at default speed.
@audience internal
fn door.open(actor)

/// Opens the door at a specific speed.
@audience public
fn door.open(actor, speed: number)

/// A flow graph.
@audience internal
graph Sandbox.DoorGraph
  member fired
",
    )
    .unwrap();
    fs::write(
        dir.join("src/b/timer.demo"),
        "\
/// Starts a timer.
@audience public
fn timer.start(ms: number)
",
    )
    .unwrap();

    let script = plugin_script("valid.py");
    let log_file = dir.join("invocations.log");
    let log_str = log_file.to_string_lossy().replace('\\', "/");

    let cfg = format!(
        r#"[audience]
levels = ["public", "internal"]
default = "public"

[[plugin]]
language = "demo"
command = ["{py}", "{script}"]
timeout_seconds = 30

[plugin.options]
log_file = "{log_str}"
stderr_msg = "plugin-stderr-passthrough"
warn_diag = "deprecated syntax"

[[source]]
language = "demo"
root = "src/b"
module = "ModB"
include = ["**/*.demo"]
audience = "public"

[[source.override]]
headers = ["timer.demo"]
audience = "internal"
force = true

[[source]]
language = "demo"
root = "src/a"
module = "ModA"
include = ["**/*.demo"]
audience = "public"
"#
    );
    fs::write(dir.join("docatlas.toml"), cfg).unwrap();

    // Run from a subfolder to verify working folder is the folder of docatlas.toml.
    let run1 = docatlas_in(&dir.join("src/a"), &["index"]);
    assert!(
        run1.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&run1.stderr)
    );
    let stderr1 = String::from_utf8_lossy(&run1.stderr);
    assert!(stderr1.contains("plugin-stderr-passthrough"), "{stderr1}");
    assert!(stderr1.contains("deprecated syntax"), "{stderr1}");

    // Exactly one process across both [[source]] entries, with files sorted by path.
    let log_lines: Vec<String> = fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(log_lines.len(), 1, "expected 1 invocation: {log_lines:?}");
    assert_eq!(log_lines[0], "src/a/door.demo,src/b/timer.demo");

    let bytes1 = fs::read(dir.join(".docatlas/symbols.json")).unwrap();
    let idx: serde_json::Value = serde_json::from_slice(&bytes1).unwrap();
    assert_eq!(idx["schema_version"], 1);

    // Check resolved imports from response.files.
    let door_file = idx["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "src/a/door.demo")
        .unwrap();
    assert_eq!(door_file["imports"][0]["target"], "timer.demo");
    assert_eq!(door_file["imports"][0]["path"], "src/b/timer.demo");

    // Check symbols: function groups, filled defaults, member audience inheritance, force override.
    let syms = idx["symbols"].as_array().unwrap();
    let by_id: std::collections::BTreeMap<&str, &serde_json::Value> = syms
        .iter()
        .map(|s| (s["id"].as_str().unwrap(), s))
        .collect();

    let open = by_id["door.open"];
    assert_eq!(open["kind"], "function_group");
    assert_eq!(open["language"], "demo");
    assert_eq!(open["module"], "ModA");
    assert_eq!(open["header"], "door.demo");
    assert_eq!(open["audience"], "public"); // most public of overloads
    assert_eq!(open["access"], "public");
    assert_eq!(open["members"].as_array().unwrap().len(), 2);
    assert_eq!(open["members"][0]["id"], "door.open(_)");
    assert_eq!(open["members"][1]["id"], "door.open(_, number)");

    let graph = by_id["Sandbox.DoorGraph"];
    assert_eq!(graph["kind"], "other");
    assert_eq!(graph["kind_label"], "flow graph");
    assert_eq!(graph["audience"], "internal");
    // Member omitted audience -> inherited enclosing type's "internal" audience.
    assert_eq!(graph["members"][0]["id"], "Sandbox.DoorGraph.fired");
    assert_eq!(graph["members"][0]["audience"], "internal");
    assert_eq!(graph["members"][0]["language"], "demo");
    assert_eq!(graph["members"][0]["module"], "ModA");
    assert_eq!(graph["members"][0]["header"], "door.demo");
    assert_eq!(graph["members"][0]["access"], "public");

    // Force override beats plugin's explicit `@audience public`.
    let timer = by_id["timer.start"];
    assert_eq!(timer["kind"], "function_group");
    assert_eq!(timer["audience"], "internal");
    assert_eq!(timer["members"][0]["audience"], "internal");

    // Second run produces identical bytes, even if the plugin emits symbols in reverse order.
    let run2 = docatlas_in(dir, &["index", "--out", "-"]);
    assert!(run2.status.success());
    assert_eq!(run2.stdout, bytes1);

    let cfg_rev = fs::read_to_string(dir.join("docatlas.toml"))
        .unwrap()
        .replace("warn_diag = \"deprecated syntax\"", "reverse = \"true\"");
    fs::write(dir.join("docatlas.toml"), cfg_rev).unwrap();
    let run3 = docatlas_in(dir, &["index", "--out", "-"]);
    assert!(run3.status.success());
    assert_eq!(run3.stdout, bytes1);
}

#[test]
fn exit_code_3_reports_unsupported_protocol_version_and_keeps_old_index() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("exit3");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.demo"), "fn a()\n").unwrap();
    let (old_idx, sentinel) = write_sentinel_index(dir);

    let script = plugin_script("bad_version.py");
    fs::write(
        dir.join("docatlas.toml"),
        format!(
            "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"{py}\", \"{script}\"]\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n"
        ),
    )
    .unwrap();

    let out = docatlas_in(dir, &["index"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("demo"), "{err}");
    assert!(err.contains("protocol_version"), "{err}");
    assert_eq!(fs::read_to_string(&old_idx).unwrap(), sentinel);
}

#[test]
fn nonzero_exit_reports_code_and_stderr_tail_ignores_stdout_and_keeps_old_index() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("fail-stderr");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.demo"), "fn a()\n").unwrap();
    let (old_idx, sentinel) = write_sentinel_index(dir);

    let script = plugin_script("fail_stderr.py");
    fs::write(
        dir.join("docatlas.toml"),
        format!(
            "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"{py}\", \"{script}\"]\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n"
        ),
    )
    .unwrap();

    let out = docatlas_in(dir, &["index"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("demo"), "{err}");
    assert!(err.contains("code 7"), "{err}");
    assert!(err.contains("syntax explosion in parser"), "{err}");
    assert_eq!(fs::read_to_string(&old_idx).unwrap(), sentinel);
}

#[test]
fn timeout_kills_plugin_in_under_5s_leaves_no_process_and_keeps_old_index() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("timeout");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.demo"), "fn a()\n").unwrap();
    let (old_idx, sentinel) = write_sentinel_index(dir);

    let pid_file = dir.join("child.pid");
    let pid_str = pid_file.to_string_lossy().replace('\\', "/");
    let script = plugin_script("hang.py");
    fs::write(
        dir.join("docatlas.toml"),
        format!(
            "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"{py}\", \"{script}\"]\ntimeout_seconds = 1\n\n[plugin.options]\npid_file = \"{pid_str}\"\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n"
        ),
    )
    .unwrap();

    let start = Instant::now();
    let out = docatlas_in(dir, &["index"]);
    let elapsed = start.elapsed();

    assert!(!out.status.success());
    assert!(
        elapsed < Duration::from_secs(5),
        "timeout test took too long: {elapsed:?}"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("demo"), "{err}");
    assert!(err.contains("timed out"), "{err}");
    assert_eq!(fs::read_to_string(&old_idx).unwrap(), sentinel);

    // Verify the child process actually started and is now gone.
    let pid_text =
        fs::read_to_string(&pid_file).expect("hang.py should have written pid_file before timeout");
    let pid: u32 = pid_text.trim().parse().unwrap();
    assert!(
        !is_pid_running(pid),
        "timed-out plugin process {pid} is still running"
    );
}

fn assert_bad_response_mode(mode: &str, expected_substrings: &[&str]) {
    let Some(py) = find_python() else {
        return;
    };
    let script = plugin_script("bad_response.py");
    let tmp = TempDir::new(mode);
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.demo"), "fn a()\n").unwrap();
    let (old_idx, sentinel) = write_sentinel_index(dir);

    fs::write(
        dir.join("docatlas.toml"),
        format!(
            "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"{py}\", \"{script}\"]\n\n[plugin.options]\nmode = \"{mode}\"\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n"
        ),
    )
    .unwrap();

    let out = docatlas_in(dir, &["index"]);
    assert!(
        !out.status.success(),
        "mode {mode} unexpectedly succeeded: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    for needle in expected_substrings {
        assert!(
            err.contains(needle),
            "mode {mode}: expected {needle:?} in stderr:\n{err}"
        );
    }
    assert_eq!(
        fs::read_to_string(&old_idx).unwrap(),
        sentinel,
        "mode {mode}: old index file was modified"
    );
}

#[test]
fn invalid_json_reports_plugin_and_keeps_old_index() {
    assert_bad_response_mode("invalid_json", &["demo", "invalid JSON"]);
    assert_bad_response_mode("bom_json", &["demo", "BOM"]);
    assert_bad_response_mode("bad_protocol_version", &["demo", "protocol_version", "99"]);
}

#[test]
fn unknown_kind_reports_plugin_symbol_and_reason_and_keeps_old_index() {
    assert_bad_response_mode("unknown_kind", &["demo", "Demo.Thing", "spaceship"]);
}

#[test]
fn unknown_audience_reports_plugin_symbol_and_reason_and_keeps_old_index() {
    assert_bad_response_mode("unknown_audience", &["demo", "Demo.Thing", "top_secret"]);
}

#[test]
fn bad_id_reports_plugin_symbol_and_reason_and_keeps_old_index() {
    assert_bad_response_mode("bad_id_empty", &["demo", "Demo.Thing", "invalid id"]);
    assert_bad_response_mode("bad_id_newline", &["demo", "invalid id"]);
    assert_bad_response_mode("bad_id_comment", &["demo", "Demo-->Thing", "invalid id"]);
}

#[test]
fn file_not_in_request_reports_plugin_symbol_and_reason_and_keeps_old_index() {
    assert_bad_response_mode(
        "unknown_file",
        &[
            "demo",
            "Demo.Thing",
            "not/in/request.demo",
            "not in the request",
        ],
    );
    assert_bad_response_mode(
        "unknown_response_file",
        &["demo", "not/in/request.demo", "not in the request"],
    );
}

#[test]
fn error_diagnostic_fails_index_and_keeps_old_index() {
    assert_bad_response_mode("error_diagnostic", &["demo", "broken asset header"]);
}

#[test]
fn concurrent_2mb_stdin_stdout_stderr_does_not_hang() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("big-io");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.demo"), "fn Big.Echo()\n").unwrap();

    let script = plugin_script("big_io.py");
    let payload = "X".repeat(2 * 1024 * 1024 + 1024);
    fs::write(
        dir.join("docatlas.toml"),
        format!(
            "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"{py}\", \"{script}\"]\ntimeout_seconds = 30\n\n[plugin.options]\npayload = \"{payload}\"\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n"
        ),
    )
    .unwrap();

    let out = docatlas_in(dir, &["index", "--out", "-"]);
    assert!(
        out.status.success(),
        "big_io failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stderr.len() >= 2 * 1024 * 1024,
        "expected >= 2 MiB stderr passthrough, got {} bytes",
        out.stderr.len()
    );
    let idx: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let syms = idx["symbols"].as_array().unwrap();
    assert_eq!(syms.len(), 1);
    assert_eq!(syms[0]["id"], "Big.Echo");
    assert_eq!(syms[0]["kind"], "function_group");
    assert_eq!(syms[0]["members"][0]["id"], "Big.Echo()");
}

#[test]
fn index_plugin_flag_runs_only_that_plugin_and_never_writes_index_out() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("plugin-flag");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src/a")).unwrap();
    fs::create_dir_all(dir.join("src/b")).unwrap();
    fs::write(dir.join("src/a/one.alpha"), "fn alpha.run()\n").unwrap();
    fs::write(dir.join("src/b/two.beta"), "fn beta.run()\n").unwrap();
    let (old_idx, sentinel) = write_sentinel_index(dir);

    let script = plugin_script("valid.py");
    let beta_marker = dir.join("beta.ran");
    let beta_marker_str = beta_marker.to_string_lossy().replace('\\', "/");

    fs::write(
        dir.join("docatlas.toml"),
        format!(
            r#"[[plugin]]
language = "alpha"
command = ["{py}", "{script}"]

[[plugin]]
language = "beta"
command = ["{py}", "{script}"]

[plugin.options]
log_file = "{beta_marker_str}"

[[source]]
language = "alpha"
root = "src/a"
include = ["**/*.alpha"]

[[source]]
language = "beta"
root = "src/b"
include = ["**/*.beta"]
"#
        ),
    )
    .unwrap();

    // Default `--plugin alpha`: prints to stdout, never touches `.docatlas/symbols.json`, never runs `beta`.
    let out = docatlas_in(dir, &["index", "--plugin", "alpha"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let idx: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(idx["symbols"].as_array().unwrap().len(), 1);
    assert_eq!(idx["symbols"][0]["id"], "alpha.run");
    assert_eq!(fs::read_to_string(&old_idx).unwrap(), sentinel);
    assert!(!beta_marker.exists(), "beta plugin should not have run");

    // With `--out custom.json`: writes to custom.json, still never touches `[index] out`.
    let custom = dir.join("custom.json");
    let out2 = docatlas_in(dir, &["index", "--plugin", "alpha", "--out", "custom.json"]);
    assert!(out2.status.success());
    assert_eq!(fs::read(&custom).unwrap(), out.stdout);
    assert_eq!(fs::read_to_string(&old_idx).unwrap(), sentinel);
}

#[test]
fn plugin_wins_over_builtin_extractor() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("wins-over-builtin");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::write(
        dir.join("scripts/override.lua"),
        "fn custom.from_plugin()\n",
    )
    .unwrap();

    let script = plugin_script("valid.py");
    fs::write(
        dir.join("docatlas.toml"),
        format!(
            "[[plugin]]\nlanguage = \"lua\"\ncommand = [\"{py}\", \"{script}\"]\n\n[[source]]\nlanguage = \"lua\"\nroot = \"scripts\"\ninclude = [\"**/*.lua\"]\n"
        ),
    )
    .unwrap();

    let out = docatlas_in(dir, &["index", "--out", "-"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let idx: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let syms = idx["symbols"].as_array().unwrap();
    assert_eq!(syms.len(), 1);
    assert_eq!(syms[0]["id"], "custom.from_plugin");
    assert_eq!(syms[0]["language"], "lua");
}

#[test]
fn build_search_and_serve_never_start_plugins() {
    let Some(py) = find_python() else {
        return;
    };
    let tmp = TempDir::new("security");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("docs/guide.md"),
        "---\ntitle: Guide\nwhen: reading the guide\n---\n# Guide\n\nHello plugin security test.\n",
    )
    .unwrap();
    fs::write(dir.join("src/a.demo"), "fn demo.hello()\n").unwrap();

    let script = plugin_script("valid.py");
    let marker = dir.join("plugin.executed");
    let marker_str = marker.to_string_lossy().replace('\\', "/");

    fs::write(
        dir.join("docatlas.toml"),
        format!(
            r#"[graph]
root = "docs"

[[plugin]]
language = "demo"
command = ["{py}", "{script}"]

[plugin.options]
log_file = "{marker_str}"

[[source]]
language = "demo"
root = "src"
include = ["**/*.demo"]
"#
        ),
    )
    .unwrap();

    // 1. `build` must not start plugins.
    let build_out = docatlas_in(dir, &["build"]);
    assert!(
        build_out.status.success(),
        "build stderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    assert!(!marker.exists(), "docatlas build must never start plugins");

    // 2. `search` (and `map`, `check`) must not start plugins.
    for cmd in [vec!["search", "guide"], vec!["map"], vec!["check"]] {
        let out = docatlas_in(dir, &cmd);
        assert!(
            out.status.success(),
            "{cmd:?} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !marker.exists(),
            "docatlas {cmd:?} must never start plugins"
        );
    }

    // 3. `serve` (MCP) must not start plugins.
    let mut serve = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .arg("serve")
        .env_remove("DOCATLAS_ROOT")
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = serve.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{}}}}"
        )
        .unwrap();
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"graph_map\",\"arguments\":{{}}}}}}"
        )
        .unwrap();
    }
    let serve_out = serve.wait_with_output().unwrap();
    assert!(serve_out.status.success());
    assert!(String::from_utf8_lossy(&serve_out.stdout).contains("guide"));
    assert!(!marker.exists(), "docatlas serve must never start plugins");

    // 4. `index` DOES start the plugin (proves the marker works).
    let idx_out = docatlas_in(dir, &["index"]);
    assert!(
        idx_out.status.success(),
        "index stderr: {}",
        String::from_utf8_lossy(&idx_out.stderr)
    );
    assert!(marker.exists(), "docatlas index should start the plugin");

    // 5. `generate` ALSO starts the plugin.
    fs::remove_file(&marker).unwrap();
    let gen_out = docatlas_in(dir, &["generate"]);
    assert!(
        gen_out.status.success(),
        "generate stderr: {}",
        String::from_utf8_lossy(&gen_out.stderr)
    );
    assert!(marker.exists(), "docatlas generate should start the plugin");
}

#[cfg(windows)]
#[test]
fn windows_cmd_and_bat_plugins_give_clear_error() {
    let tmp = TempDir::new("win-batch");
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.demo"), "fn a()\n").unwrap();
    fs::write(dir.join("run.cmd"), "@echo off\r\n").unwrap();
    let (old_idx, sentinel) = write_sentinel_index(dir);

    fs::write(
        dir.join("docatlas.toml"),
        "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"./run.cmd\"]\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n",
    )
    .unwrap();

    let out = docatlas_in(dir, &["index"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("demo"), "{err}");
    assert!(err.contains("without a shell"), "{err}");
    assert_eq!(fs::read_to_string(&old_idx).unwrap(), sentinel);
}
