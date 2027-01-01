//! Copy images and downloads linked from pages.

use crate::graph::resolve_rel;
use crate::site::build::{all_folder_prefixes, BuildPlan, MANIFEST};
use crate::site::paths::{html_path, path_key};
use crate::site::redact::percent_decode;
use crate::site::template::escape_html;
use crate::site::versions::read_manifest;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path};

/// Copies the linked files `paths` into the site and adds them to `written`, which has all files
/// that the build made itself. Those are never replaced: such a link leads to the made file.
/// Returns the warnings.
pub fn copy_assets(
    plan: &BuildPlan,
    paths: &BTreeSet<String>,
    written: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    if paths.is_empty() {
        return Ok(warnings);
    }
    let made = Made::new(written, &versions_at(&plan.out));
    let left_out = left_out_addresses(&plan.gated);
    let out = plan.out.canonicalize().map_err(|e| e.to_string())?;
    for rel in paths {
        let src = plan
            .graph
            .root
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let dest = plan
            .out
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let bytes = fs::read(&src).map_err(|e| format!("read asset {}: {e}", src.display()))?;
        // The file system can take two spellings for one file. Then it knows the name it has.
        let on_disk = dest.canonicalize().ok().and_then(|p| {
            let below = p.strip_prefix(&out).ok()?;
            Some(below.to_string_lossy().into_owned())
        });
        if made.has(rel) || on_disk.is_some_and(|p| made.has(&p)) {
            // The logo can be a linked file too: nothing is lost then.
            if !fs::read(&dest).is_ok_and(|own| own == bytes) {
                warnings.push(format!(
                    "linked file not copied: {rel}: the site has its own file at this address"
                ));
            }
            continue;
        }
        // Without a warning: it would name a page that this build leaves out.
        if left_out.contains(&path_key(rel)) {
            continue;
        }
        crate::config::write_if_changed(&dest, &bytes)?;
        written.push(rel.clone());
    }
    Ok(warnings)
}

/// The paths that the build made itself, as `path_key`.
struct Made {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
}

impl Made {
    /// `written`, and the files and whole folders `others`.
    fn new(written: &[String], others: &[String]) -> Self {
        // The list of files is written last, and all below `_docatlas/` belongs to docatlas.
        let files: BTreeSet<String> = written
            .iter()
            .map(String::as_str)
            .chain(others.iter().map(String::as_str))
            .chain([MANIFEST, "_docatlas"])
            .map(path_key)
            .collect();
        let folders = all_folder_prefixes(&files);
        Made { files, folders }
    }

    /// True when a file at `path` would replace a made file, or stand where one needs a folder.
    fn has(&self, path: &str) -> bool {
        let key = path_key(path);
        let above = key.match_indices('/').map(|(at, _)| &key[..at]);
        self.folders.contains(&key)
            || above
                .chain([key.as_str()])
                .any(|path| self.files.contains(path))
    }
}

/// What `docatlas build --version` keeps in `out`, when this build without `--version` goes to the
/// same folder: the list of versions and the folder of each. A `versions.json` that the last build
/// copied from the graph is no such list.
fn versions_at(out: &Path) -> Vec<String> {
    let copied = fs::read_to_string(out.join(MANIFEST))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
        .is_some_and(|files| files.iter().any(|f| path_key(f) == "versions.json"));
    match read_manifest(out) {
        Ok(Some(versions)) if !copied => ["versions.json", "versions.js"]
            .map(String::from)
            .into_iter()
            .chain(versions.list)
            .collect(),
        _ => Vec::new(),
    }
}

/// The addresses that the pages `gated` and the lists of their folders have in another build. An
/// old copy of such a page can lie beside its source.
fn left_out_addresses(gated: &BTreeSet<String>) -> BTreeSet<String> {
    let lists = all_folder_prefixes(gated);
    gated
        .iter()
        .map(|id| html_path(id))
        .chain(lists.iter().map(|folder| format!("{folder}/index.html")))
        .map(|path| path_key(&path))
        .collect()
}

/// What a link that names no page of the graph points at.
#[derive(Debug, PartialEq)]
pub enum FileLink {
    /// Another site, an anchor, a folder, or an address from the root of the web server.
    Other,
    /// A file to copy: its path below the graph root, and the query and anchor of the link.
    File { path: String, suffix: String },
    /// A file that the site does not get.
    NotCopied {
        /// The path, when no file has it.
        missing: Option<String>,
        /// Only the text and the path stay of a markdown link.
        as_text: bool,
    },
}

/// Resolves the address `href` of a link on the page `from_id`.
pub fn file_link(graph_root: &Path, from_id: &str, href: &str) -> FileLink {
    let whole = href.split('#').next().unwrap_or_default();
    let plain = whole.split('?').next().unwrap_or_default();
    if plain.is_empty() || href.starts_with("//") || has_scheme(whole) {
        return FileLink::Other;
    }
    let decoded = percent_decode(plain);
    // A file can have a "?" or "%" in its name.
    for (path, len) in [
        (whole, whole.len()),
        (&percent_decode(whole), whole.len()),
        (plain, plain.len()),
        (&decoded, plain.len()),
    ] {
        if let Some(path) = file_below(graph_root, from_id, path) {
            let suffix = href[len..].to_string();
            return FileLink::File { path, suffix };
        }
    }
    let path = decoded.as_str();
    let outside = leaves_root(from_id, path);
    let file = if outside {
        let folder = Path::new(from_id).parent().unwrap_or(Path::new(""));
        graph_root.join(folder).join(path)
    } else {
        graph_root.join(resolve_rel(from_id, path))
    };
    let missing = !path.starts_with('/') && !file.exists();
    let as_text = outside || path.starts_with("..") || file.is_file();
    if !missing && !as_text {
        return FileLink::Other;
    }
    FileLink::NotCopied {
        missing: missing.then(|| path.to_string()),
        as_text,
    }
}

/// The path below the graph root of a file that the site may get. Never a markdown file: its
/// source can have parts that the build leaves out.
fn file_below(graph_root: &Path, from_id: &str, path: &str) -> Option<String> {
    if leaves_root(from_id, path) {
        return None;
    }
    let rel = resolve_rel(from_id, path);
    let file = graph_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !file.is_file() {
        return None;
    }
    // A link of the file system can lead out of the root, or to a page.
    let canon = file.canonicalize().ok()?;
    let root = graph_root
        .canonicalize()
        .unwrap_or_else(|_| graph_root.to_path_buf());
    let markdown = canon
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"));
    (canon.starts_with(&root) && !markdown).then_some(rel)
}

/// True when the path goes above the graph root on its way.
fn leaves_root(from_id: &str, path: &str) -> bool {
    let mut depth = if path.starts_with('/') {
        0
    } else {
        from_id.matches('/').count()
    };
    for part in Path::new(path).components() {
        match part {
            Component::ParentDir if depth == 0 => return true,
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            _ => {}
        }
    }
    false
}

/// True for `mailto:x`, `https://x` and the like.
fn has_scheme(href: &str) -> bool {
    href.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

pub fn code_path_text(href: &str) -> String {
    format!("<code>{}</code>", escape_html(href))
}
