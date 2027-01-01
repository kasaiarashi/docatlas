//! Integration and golden tests for `docatlas index` (Lua tree-sitter extractor).
//! Owner: lane `extract`.

use std::path::Path;
use std::process::{Command, Output};

#[cfg(feature = "lang-lua")]
struct TempDir(std::path::PathBuf);

#[cfg(feature = "lang-lua")]
impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("docatlas-lua-test-{tag}-{pid}-{n}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(feature = "lang-lua")]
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

#[cfg(feature = "lang-lua")]
#[test]
fn lua_fixtures_match_golden_json() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--config",
            "tests/fixtures/lua/docatlas.toml",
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
    let expected = include_str!("fixtures/lua/expected.json").replace("\r\n", "\n");
    assert_eq!(actual, expected);

    let parsed: serde_json::Value = serde_json::from_str(&actual).unwrap();
    assert_eq!(parsed["files"].as_array().unwrap().len(), 7);
    assert_eq!(parsed["symbols"].as_array().unwrap().len(), 9);
}

#[cfg(feature = "lang-lua")]
#[test]
fn two_scripts_defining_on_update_produce_two_symbols() {
    let tmp = TempDir::new("on-update");
    let scripts = tmp.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(
        scripts.join("guard.lua"),
        "-- Guard AI.\nfunction OnUpdate(entity, dt) end\n",
    )
    .unwrap();
    std::fs::write(
        scripts.join("turret.lua"),
        "-- Turret AI.\nfunction OnUpdate(entity, dt) end\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("docatlas.toml"),
        "[[source]]\nlanguage = \"lua\"\nroot = \"scripts\"\nmodule = \"Game\"\n",
    )
    .unwrap();

    let out = docatlas_in(tmp.path(), &["index", "--out", "-"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let symbols = parsed["symbols"].as_array().unwrap();
    assert_eq!(symbols.len(), 2);
    assert_eq!(symbols[0]["id"], "Game.guard");
    assert_eq!(symbols[0]["members"][0]["id"], "Game.guard.OnUpdate(_, _)");
    assert_eq!(symbols[1]["id"], "Game.turret");
    assert_eq!(symbols[1]["members"][0]["id"], "Game.turret.OnUpdate(_, _)");
}

#[cfg(feature = "lang-lua")]
#[test]
fn require_resolution_covers_prefix_dots_init_and_unknown() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--config",
            "tests/fixtures/lua/docatlas.toml",
            "--out",
            "-",
        ],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let guard_a = parsed["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "games/Arena/scripts/guard_a.lua")
        .expect("guard_a.lua missing");
    let imports = guard_a["imports"].as_array().unwrap();
    let by_target: std::collections::BTreeMap<&str, Option<&str>> = imports
        .iter()
        .map(|i| (i["target"].as_str().unwrap(), i["path"].as_str()))
        .collect();

    // Longest prefix wins over `/Game/`.
    assert_eq!(by_target["/Game/Overrides/patch"], Some("extras/patch.lua"));
    // Prefix with `{module}` substitution.
    assert_eq!(
        by_target["/Game/player.lua"],
        Some("games/Arena/scripts/player.lua")
    );
    // Static prefix.
    assert_eq!(
        by_target["/Shared/util/math.lua"],
        Some("games/Shared/scripts/util/math.lua")
    );
    // Dot notation below a source root.
    assert_eq!(
        by_target["util.math"],
        Some("games/Shared/scripts/util/math.lua")
    );
    // `init.lua` fallback below a source root.
    assert_eq!(by_target["net"], Some("games/Shared/scripts/net/init.lua"));
    // Unknown target keeps target text and omits `path`.
    assert_eq!(by_target["does.not.exist"], None);
    // Computed require expression is ignored.
    assert_eq!(by_target.len(), 6);
}

#[cfg(feature = "lang-lua")]
#[test]
fn lua_access_config_includes_internal_and_private_when_listed() {
    let tmp = TempDir::new("access");
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(
        manifest_dir().join("tests/fixtures/lua/stubs/01_meta_globals.lua"),
        src.join("01_meta_globals.lua"),
    )
    .unwrap();
    std::fs::copy(
        manifest_dir().join("tests/fixtures/lua/games/Shared/scripts/util/math.lua"),
        src.join("math.lua"),
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("docatlas.toml"),
        "[[source]]\nlanguage = \"lua\"\nroot = \"src\"\nmodule = \"All\"\n\n[lua]\naccess = [\"public\", \"protected\", \"internal\", \"private\"]\n",
    )
    .unwrap();

    let out = docatlas_in(tmp.path(), &["index", "--out", "-"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let symbols = parsed["symbols"].as_array().unwrap();

    let gate = symbols.iter().find(|s| s["id"] == "gate").unwrap();
    let gate_members: std::collections::BTreeMap<&str, &str> = gate["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["access"].as_str().unwrap()))
        .collect();
    assert_eq!(gate_members["gate.internal_flags"], "internal");
    assert_eq!(gate_members["gate.secret_token"], "private");
    assert_eq!(gate_members["gate.dump_state()"], "internal");
    assert_eq!(gate_members["gate.reset_internal()"], "private");

    let math = symbols.iter().find(|s| s["id"] == "All.math").unwrap();
    let clamp = math["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "All.math.clamp01(_)")
        .expect("private local function clamp01 should be included");
    assert_eq!(clamp["access"], "private");
}

#[cfg(feature = "lang-lua")]
#[test]
fn shuffled_file_order_produces_identical_bytes() {
    let fixtures = manifest_dir().join("tests/fixtures/lua");
    let tmp = TempDir::new("shuffle");

    let files = [
        ("stubs/01_meta_globals.lua", "Stubs", "stubs"),
        (
            "games/Shared/scripts/util/math.lua",
            "Shared",
            "games/Shared/scripts",
        ),
        (
            "games/Shared/scripts/net/init.lua",
            "Shared",
            "games/Shared/scripts",
        ),
        (
            "games/Arena/scripts/player.lua",
            "Arena",
            "games/Arena/scripts",
        ),
        (
            "games/Arena/scripts/guard_a.lua",
            "Arena",
            "games/Arena/scripts",
        ),
        (
            "games/Arena/scripts/guard_b.lua",
            "Arena",
            "games/Arena/scripts",
        ),
        ("extras/patch.lua", "Extras", "extras"),
    ];
    for (rel, _, _) in &files {
        let dst = tmp.path().join(rel);
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::copy(fixtures.join(rel), dst).unwrap();
    }

    let make_cfg = |order: &[(&str, &str, &str)]| -> String {
        let mut toml = String::from(
            "[lua]\naccess = [\"public\", \"protected\"]\ncomment_skip = [\"Copyright (c)\", \"SPDX-\"]\n\n[lua.require_roots]\n\"/Shared/\" = \"games/Shared/scripts/\"\n\"/Game/\" = \"games/{module}/scripts/\"\n\"/Game/Overrides/\" = \"extras/\"\n\n",
        );
        for (rel, module, root) in order {
            let include = rel.strip_prefix(&format!("{root}/")).unwrap();
            toml.push_str(&format!(
                "[[source]]\nlanguage = \"lua\"\nroot = \"{root}\"\nmodule = \"{module}\"\ninclude = [\"{include}\"]\n\n"
            ));
        }
        toml
    };

    let mut reversed = files.to_vec();
    reversed.reverse();

    let cfg_fwd = tmp.path().join("fwd.toml");
    let cfg_rev = tmp.path().join("rev.toml");
    std::fs::write(&cfg_fwd, make_cfg(&files)).unwrap();
    std::fs::write(&cfg_rev, make_cfg(&reversed)).unwrap();

    let out_fwd = docatlas_in(tmp.path(), &["index", "--config", "fwd.toml", "--out", "-"]);
    let out_rev = docatlas_in(tmp.path(), &["index", "--config", "rev.toml", "--out", "-"]);
    assert!(out_fwd.status.success());
    assert!(out_rev.status.success());
    assert_eq!(out_fwd.stdout, out_rev.stdout);

    let expected = include_str!("fixtures/lua/expected.json").replace("\r\n", "\n");
    assert_eq!(String::from_utf8(out_fwd.stdout).unwrap(), expected);
}

#[cfg(feature = "lang-lua")]
#[test]
fn damaged_lua_input_does_not_panic() {
    let tmp = TempDir::new("damaged");
    std::fs::write(
        tmp.path().join("broken1.lua"),
        "local M = { a = function(x, ;;; \nfunction M:bad( \n--[[ unclosed block comment",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("broken2.lua"),
        "---@class \n---@field \n---@param \n---@return \nlocal s = \"unterminated string\nrequire(\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("broken3.lua"),
        b"-- invalid utf8: \xff\xfe\nfunction ValidAfterBadBytes(x) return x end\n",
    )
    .unwrap();

    let out = docatlas_in(
        tmp.path(),
        &["index", "--lang", "lua", "--root", ".", "--out", "-"],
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
        .any(|s| s["id"] == "broken3"));
}

#[cfg(feature = "lang-lua")]
#[test]
fn configured_lua_plugin_wins_over_builtin_extractor() {
    let tmp = TempDir::new("plugin-wins");
    let src = tmp.path().join("scripts");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.lua"), "function OnStart() end\n").unwrap();
    std::fs::write(
        tmp.path().join("docatlas.toml"),
        "[[plugin]]\nlanguage = \"lua\"\ncommand = [\"./missing-lua-plugin/extract\"]\n\n[[source]]\nlanguage = \"lua\"\nroot = \"scripts\"\ninclude = [\"**/*.lua\"]\n",
    )
    .unwrap();

    let out = docatlas_in(tmp.path(), &["index", "--out", "-"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("plugin \"lua\""),
        "expected plugin to win over built-in lua extractor, got: {err}"
    );
}

#[cfg(not(feature = "lang-lua"))]
#[test]
fn reports_missing_lang_lua_feature() {
    let out = docatlas_in(
        manifest_dir(),
        &[
            "index",
            "--lang",
            "lua",
            "--root",
            "tests/fixtures/lua/stubs",
            "--out",
            "-",
        ],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("lang-lua"), "unexpected stderr: {err}");
}
