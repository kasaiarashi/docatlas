//! Versioned site roots: `versions.json`, redirect, and ordering. Contract: docs/design/site.md §Versions.

use crate::config::{write_if_changed, Versions};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

const RESERVED_WINDOWS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VersionManifest {
    pub latest: String,
    pub list: Vec<String>,
}

/// Names that the root of a versioned site uses itself. Compared without regard to case.
const RESERVED_ROOT: &[&str] = &[
    "index.html",
    "versions.json",
    "versions.js",
    "404.html",
    "_docatlas",
];

/// A version folder name: letters, digits, `.`, `-`, `_`. Rejects names that start with a dot,
/// names that the site root uses and names Windows forbids.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("version name is empty".into());
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_';
    if name.starts_with('.') || name.ends_with('.') || !name.chars().all(allowed) {
        return Err(format!("invalid version name: {name}"));
    }
    if RESERVED_ROOT.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(format!(
            "invalid version name: {name} (the site root uses this name)"
        ));
    }
    let upper = name.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or(&upper);
    if RESERVED_WINDOWS.contains(&stem) {
        return Err(format!("invalid version name: {name}"));
    }
    Ok(())
}

/// The name without one leading `v` or `V` before a digit.
fn without_v(name: &str) -> &str {
    match name.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        _ => name,
    }
}

fn is_numbered(name: &str) -> bool {
    without_v(name).starts_with(|c: char| c.is_ascii_digit())
}

/// The dotted numbers of a version, and the suffix that makes it a preview: what stands behind the
/// first `-`, or from the first letter behind the numbers (`2.0.0rc1`, `1.2.beta`). A name without a
/// number has no suffix.
fn split_suffix(name: &str) -> (&str, Option<&str>) {
    let core = without_v(name);
    if !is_numbered(name) {
        return (core, None);
    }
    match core.find(|c: char| !c.is_ascii_digit() && c != '.') {
        Some(at) => (
            core[..at].trim_end_matches('.'),
            Some(core[at..].trim_start_matches('-')),
        ),
        None => (core, None),
    }
}

/// A numbered version without a suffix.
fn is_release(name: &str) -> bool {
    is_numbered(name) && split_suffix(name).1.is_none()
}

/// Text order in which each run of digits compares as a number.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        if a.is_empty() || b.is_empty() {
            return a.len().cmp(&b.len());
        }
        let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let (na, nb) = (digits(a), digits(b));
        if na > 0 && nb > 0 {
            // No parsing, so a long number cannot overflow.
            let x = a[..na].trim_start_matches('0');
            let y = b[..nb].trim_start_matches('0');
            match x.len().cmp(&y.len()).then_with(|| x.cmp(y)) {
                Ordering::Equal => (a, b) = (&a[na..], &b[nb..]),
                o => return o,
            }
        } else {
            let (x, y) = (a.chars().next(), b.chars().next());
            match x.cmp(&y) {
                Ordering::Equal => {
                    let len = x.map_or(0, char::len_utf8);
                    (a, b) = (&a[len..], &b[len..]);
                }
                o => return o,
            }
        }
    }
}

/// Total order, older first. Names without a number are older than every numbered one. Then the
/// dotted parts count, then a release beats a suffix, and last the name itself decides.
pub fn version_cmp(a: &str, b: &str) -> Ordering {
    let numbered = is_numbered(a).cmp(&is_numbered(b));
    if numbered != Ordering::Equal {
        return numbered;
    }
    let (core_a, suffix_a) = split_suffix(a);
    let (core_b, suffix_b) = split_suffix(b);
    let mut parts_a = core_a.split('.');
    let mut parts_b = core_b.split('.');
    loop {
        let (x, y) = (parts_a.next(), parts_b.next());
        if x.is_none() && y.is_none() {
            break;
        }
        match natural_cmp(x.unwrap_or("0"), y.unwrap_or("0")) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    let suffix = match (suffix_a, suffix_b) {
        (None, None) => Ordering::Equal,
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (Some(x), Some(y)) => natural_cmp(x, y),
    };
    suffix.then_with(|| a.cmp(b))
}

/// Merge the existing file, config and this build; keep only folders that exist; newest first.
pub fn merged_list(
    existing: Option<&VersionManifest>,
    config: &Versions,
    built: &str,
    site_root: &Path,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut push = |v: &str| {
        if validate_name(v).is_ok() && site_root.join(v).is_dir() && !names.iter().any(|x| x == v) {
            names.push(v.to_string());
        }
    };
    if let Some(m) = existing {
        for v in &m.list {
            push(v);
        }
    }
    for v in &config.list {
        push(v);
    }
    push(built);
    names.sort_by(|a, b| version_cmp(b, a));
    names
}

/// The target of the redirect, always a name of `list` (newest first). `previous` is the latest of
/// the existing file, `configured` is `[versions] latest`; either one can be empty.
pub fn pick_latest(list: &[String], previous: &str, configured: &str) -> String {
    let release = list.iter().find(|v| is_release(v));
    let Some(mut latest) = release.or(list.first()).map(String::as_str) else {
        return String::new();
    };
    let listed = |name: &str| list.iter().any(|v| v == name);
    let previous = Some(previous).filter(|p| listed(p));
    if let Some(p) = previous {
        let preview = !is_release(p) && release.is_some();
        if !preview && version_cmp(p, latest) == Ordering::Greater {
            latest = p;
        }
    }
    if listed(configured) && previous.is_none_or(|p| version_cmp(configured, p) != Ordering::Less) {
        latest = configured;
    }
    latest.to_string()
}

/// The existing `versions.json`, if any. A damaged file is an error, so that no version gets lost.
pub fn read_manifest(site_root: &Path) -> Result<Option<VersionManifest>, String> {
    let path = site_root.join("versions.json");
    let fail = |e: String| format!("cannot read {}: {e}", path.display());
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(e.to_string())),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| fail(e.to_string()))
}

/// Relative path from a page id to the shared `versions.js` at the site root (parent of the version folder).
pub fn versions_js_href(from_id: &str) -> String {
    let up = from_id.split('/').count();
    format!("{}versions.js", "../".repeat(up))
}

/// After a versioned build, refresh the files at `site_root` (not inside the version folder).
pub fn write_site_root(
    site_root: &Path,
    built: &str,
    config: &Versions,
    not_found: &str,
) -> Result<(), String> {
    validate_name(built)?;
    fs::create_dir_all(site_root).map_err(|e| e.to_string())?;
    let existing = read_manifest(site_root)?;
    let previous = existing.as_ref().map_or("", |m| m.latest.as_str());
    let list = merged_list(existing.as_ref(), config, built, site_root);
    let latest = pick_latest(&list, previous, &config.latest);
    let manifest = VersionManifest {
        latest: latest.clone(),
        list,
    };
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    write_if_changed(&site_root.join("versions.json"), json.as_bytes())?;
    let js = format!(
        "docatlas.load(\"versions\", {});",
        serde_json::to_string(&manifest).map_err(|e| e.to_string())?
    );
    write_if_changed(&site_root.join("versions.js"), js.as_bytes())?;
    let redirect = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="refresh" content="0; url={latest}/index.html">
<title>Documentation</title>
<script>location.replace("{latest}/index.html");</script>
</head>
<body><p><a href="{latest}/index.html">Latest documentation ({latest})</a></p></body>
</html>
"#
    );
    write_if_changed(&site_root.join("index.html"), redirect.as_bytes())?;
    // GitHub Pages reads both files only at the root of the published folder. Without `.nojekyll`
    // it leaves out every `_docatlas` folder.
    write_if_changed(&site_root.join(".nojekyll"), b"")?;
    write_if_changed(&site_root.join("404.html"), not_found.as_bytes())?;
    Ok(())
}

pub(crate) const VERSIONS_UI_JS: &str = include_str!("../../assets/versions.js");

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn version_order_numeric_and_prerelease() {
        assert_eq!(version_cmp("1.10.0", "1.9.0"), Ordering::Greater);
        assert_eq!(version_cmp("1.9.0", "1.10.0"), Ordering::Less);
        assert_eq!(version_cmp("1.2.0", "1.2.0-rc1"), Ordering::Greater);
        assert_eq!(version_cmp("1.2.0-rc1", "1.2.0"), Ordering::Less);
        assert_eq!(version_cmp("2.0.0", "2.0.0"), Ordering::Equal);
    }

    #[test]
    fn validate_rejects_bad_names() {
        assert!(validate_name("1.2.0").is_ok());
        assert!(validate_name("1.2.0-rc1").is_ok());
        assert!(validate_name("..").is_err());
        assert!(validate_name("CON").is_err());
        assert!(validate_name("a/b").is_err());
        for name in [
            "index.html",
            "Versions.JSON",
            "versions.js",
            ".nojekyll",
            "_DocAtlas",
            "404.html",
            ".hidden",
            ".",
            "1.0.",
            "1 0",
        ] {
            assert!(validate_name(name).is_err(), "{name}");
        }
        for name in ["v1.0", "main", "_next"] {
            assert!(validate_name(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn latest_never_moves_back_and_union_keeps_extra_folder() {
        let dir = std::env::temp_dir().join(format!("docatlas-ver-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("1.1.0")).unwrap();
        fs::create_dir_all(dir.join("1.2.0")).unwrap();
        let existing = VersionManifest {
            latest: "1.2.0".into(),
            list: vec!["1.2.0".into(), "1.1.0".into()],
        };
        let short = Versions {
            list: vec!["1.1.0".into()],
            latest: String::new(),
        };
        let list = merged_list(Some(&existing), &short, "1.1.0", &dir);
        assert!(list.contains(&"1.2.0".to_string()));
        let latest = pick_latest(&list, "1.2.0", "");
        assert_eq!(latest, "1.2.0");
        let _ = fs::remove_dir_all(&dir);
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn newest_first(list: &[&str]) -> Vec<String> {
        let mut list = names(list);
        list.sort_by(|a, b| version_cmp(b, a));
        list
    }

    #[test]
    fn order_ignores_a_leading_v_and_compares_numbers() {
        assert_eq!(
            newest_first(&["v1.9.0", "v2.0.0", "v1.10.0"]),
            names(&["v2.0.0", "v1.10.0", "v1.9.0"])
        );
        assert_eq!(version_cmp("V2", "1.9"), Ordering::Greater);
        assert_eq!(version_cmp("1.0.0-rc10", "1.0.0-rc2"), Ordering::Greater);
        assert_eq!(
            newest_first(&["main", "0.1", "dev"]),
            names(&["0.1", "main", "dev"])
        );
        assert_eq!(version_cmp("1.2", "1.2.0"), Ordering::Less);
        assert_eq!(version_cmp("1.2.0", "1.2"), Ordering::Greater);
    }

    #[test]
    fn the_list_does_not_depend_on_the_order_of_the_builds() {
        let all = [
            "1.2",
            "1.2.0",
            "v1.2.0",
            "1.02",
            "1.2.0-rc2",
            "1.2.0-rc10",
            "main",
        ];
        let expected = newest_first(&all);
        for shift in 0..all.len() {
            let mut turned = all.to_vec();
            turned.rotate_left(shift);
            assert_eq!(newest_first(&turned), expected);
            turned.reverse();
            assert_eq!(newest_first(&turned), expected);
        }
    }

    #[test]
    fn latest_is_the_newest_release() {
        let list = newest_first(&["1.9.0", "2.0.0-rc1", "main"]);
        assert_eq!(pick_latest(&list, "", ""), "1.9.0");
        let previews = newest_first(&["2.0.0-rc1", "2.0.0-rc2", "main"]);
        assert_eq!(pick_latest(&previews, "", ""), "2.0.0-rc2");
        assert_eq!(pick_latest(&newest_first(&["main"]), "", ""), "main");
    }

    #[test]
    fn letters_behind_the_numbers_are_a_suffix() {
        for name in [
            "2.0.0rc1",
            "2.0.0b2",
            "1.2beta",
            "v1.2.beta",
            "2.0.0_1",
            "1.0-rc1",
        ] {
            assert!(!is_release(name), "{name}");
        }
        for name in ["2.0.0", "v2", "1.02"] {
            assert!(is_release(name), "{name}");
        }
        let all = [
            "2.0.0",
            "2.0.0rc10",
            "2.0.0rc2",
            "2.0.0-rc2",
            "2.0.0b2",
            "2.0.0a1",
            "1.9.0",
            "1.2",
            "1.2beta",
            "main",
        ];
        for shift in 0..all.len() {
            let mut turned = all.to_vec();
            turned.rotate_left(shift);
            assert_eq!(newest_first(&turned), names(&all));
        }
        let list = newest_first(&["1.9.0", "2.0.0rc1"]);
        assert_eq!(pick_latest(&list, "", ""), "1.9.0");
        assert_eq!(pick_latest(&list, "2.0.0rc1", ""), "1.9.0");
        assert_eq!(version_cmp("2.0.0", "2.0.0rc1"), Ordering::Greater);
    }

    #[test]
    fn latest_of_the_existing_file_and_of_the_config() {
        let list = newest_first(&["1.0.0", "2.0.0", "3.0.0-rc1"]);
        // The existing latest wins over an older result, but not as a preview beside a release.
        let kept = newest_first(&["1.0.0", "main"]);
        assert_eq!(pick_latest(&kept, "main", ""), "1.0.0");
        assert_eq!(pick_latest(&list, "3.0.0-rc1", ""), "2.0.0");
        assert_eq!(pick_latest(&list, "1.0.0", ""), "2.0.0");
        // The configured latest keeps a project on 1.0.0 while 2.0.0 is a preview.
        assert_eq!(pick_latest(&list, "1.0.0", "1.0.0"), "1.0.0");
        assert_eq!(pick_latest(&list, "", "1.0.0"), "1.0.0");
        // It cannot move the latest back, and it can move it forward to a preview.
        assert_eq!(pick_latest(&list, "2.0.0", "1.0.0"), "2.0.0");
        assert_eq!(pick_latest(&list, "2.0.0", "3.0.0-rc1"), "3.0.0-rc1");
        // Names without a folder do not count.
        assert_eq!(pick_latest(&list, "9.0.0", "8.0.0"), "2.0.0");
        assert_eq!(pick_latest(&list, "9.0.0", "1.0.0"), "1.0.0");
    }
}
