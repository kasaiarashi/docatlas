//! Checks that the fixtures obey the contract in docs/design, through the program itself.

use std::path::Path;
use std::process::{Command, Output};

fn docatlas(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(args)
        .env_remove("DOCATLAS_ROOT")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"))
        .output()
        .unwrap()
}

fn stdout(args: &[&str]) -> String {
    let out = docatlas(args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn fixture_graph_has_twelve_guides_and_no_dangling_link() {
    let check = stdout(&["--root", "graph", "check"]);
    assert!(check.ends_with(" 0 dangling links\n"), "{check}");
    let map = stdout(&["--root", "graph", "map"]);
    let guides = map.lines().filter(|l| !l.starts_with("api/")).count();
    assert_eq!(guides, 12);
}

#[test]
fn a_generated_page_is_an_ordinary_node() {
    let links = stdout(&["--root", "graph", "links", "api/Atlas.Net.Client"]);
    assert!(links.contains("guides/connect | Connect to a server"));
    let id = "api/Atlas.Net.Client#atlas-net-client-connect-std-string-view-uint16-t-int";
    let section = stdout(&["--root", "graph", "get", id]);
    assert!(section.contains("Connects and waits for the handshake."));
}

/// Each symbol of the index has one page, and each page has a symbol.
#[test]
fn fixture_pages_match_the_fixture_index() {
    let text = include_str!("fixtures/symbols.json");
    let index: serde_json::Value = serde_json::from_str(text).unwrap();
    let mut symbols: Vec<String> = index["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["qualified_name"].as_str().unwrap().to_string())
        .collect();
    let map = stdout(&["--root", "graph", "map"]);
    let mut pages: Vec<String> = map
        .lines()
        .filter(|l| l.starts_with("api/"))
        .map(|l| l.split(" | ").nth(1).unwrap().to_string())
        .collect();
    symbols.sort();
    pages.sort();
    assert_eq!(symbols, pages);
}
