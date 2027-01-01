//! Node ids to relative HTML paths. Contract: docs/design/site.md §Addresses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

const FORBIDDEN: &[char] = &['<', '>', ':', '"', '|', '?', '*', '\\'];

pub fn validate_ids(ids: &BTreeSet<String>) -> Result<(), String> {
    let mut lower: BTreeMap<String, String> = BTreeMap::new();
    for id in ids {
        if id == "404" || id.starts_with("_docatlas/") {
            return Err(format!("invalid node id: {id}"));
        }
        for seg in id.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(format!("invalid segment in node id: {id}"));
            }
            if seg.chars().any(|c| FORBIDDEN.contains(&c)) {
                return Err(format!("invalid character in node id: {id}"));
            }
        }
        if id.starts_with('/') {
            return Err(format!("invalid node id: {id}"));
        }
        let key = id.to_ascii_lowercase();
        if let Some(prev) = lower.get(&key) {
            if prev != id {
                return Err(format!("node ids differ only in case: {prev} and {id}"));
            }
        } else {
            lower.insert(key, id.clone());
        }
    }
    Ok(())
}

/// The file of a page below the site root.
pub fn html_path(id: &str) -> String {
    format!("{id}.html")
}

/// One key for all spellings of a path that macOS or Windows takes for the same file.
pub fn path_key(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    parts.join("/")
}

/// The address of a page: `html_path` with percent-encoded segments.
pub fn html_file(id: &str) -> String {
    format!("{}.html", encode_path(id))
}

fn encode_path(id: &str) -> String {
    id.split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn encode_segment(seg: &str) -> String {
    let mut out = String::new();
    for c in seg.chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => out.push(c),
            _ => {
                for b in c.encode_utf8(&mut [0; 4]).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

/// Relative prefix from the directory of `from_id`'s page to the site root (`../` chain).
pub fn root_prefix(from_id: &str) -> String {
    let depth = from_id.split('/').count().saturating_sub(1);
    if depth == 0 {
        String::new()
    } else {
        "../".repeat(depth)
    }
}

/// Link from page `from_id` to node `to_id` (and optional anchor).
pub fn page_href(from_id: &str, to_id: &str, anchor: Option<&str>) -> String {
    let mut href = rel_path(from_id, to_id);
    if let Some(a) = anchor {
        href.push('#');
        href.push_str(a);
    }
    href
}

pub fn rel_path(from_id: &str, to_id: &str) -> String {
    rel_file(from_id, &html_file(to_id))
}

/// Link from page `from_id` to a file that is copied to the path `file` of the site.
pub fn asset_href(from_id: &str, file: &str) -> String {
    rel_file(from_id, &encode_path(file))
}

fn rel_file(from_id: &str, to_file: &str) -> String {
    let from = Path::new(from_id);
    let from_dir = from.parent().unwrap_or(Path::new(""));
    let to_path = Path::new(to_file);
    let rel_dir = path_relative(from_dir, to_path.parent().unwrap_or(Path::new("")));
    let name = to_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if rel_dir == "." {
        name
    } else {
        format!("{rel_dir}/{name}")
    }
}

fn path_relative(from: &Path, to: &Path) -> String {
    let from_comps: Vec<_> = from.components().collect();
    let to_comps: Vec<_> = to.components().collect();
    let mut i = 0;
    while i < from_comps.len() && i < to_comps.len() && from_comps[i] == to_comps[i] {
        i += 1;
    }
    let mut out: Vec<String> = Vec::new();
    for _ in i..from_comps.len() {
        out.push("..".to_string());
    }
    for c in &to_comps[i..] {
        if let Component::Normal(s) = c {
            out.push(s.to_string_lossy().to_string());
        }
    }
    if out.is_empty() {
        ".".to_string()
    } else {
        out.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_prefix_depth() {
        assert_eq!(root_prefix("index"), "");
        assert_eq!(root_prefix("guides/connect"), "../");
        assert_eq!(root_prefix("architecture/systems/protocol"), "../../");
    }

    #[test]
    fn relative_links() {
        assert_eq!(
            rel_path("guides/connect", "api/Atlas.Net.Client"),
            "../api/Atlas.Net.Client.html"
        );
        assert_eq!(rel_path("guides/connect", "guides/install"), "install.html");
    }
}
