//! Sizes of a built site, and the site as one zip file (`build --archive`).

use crate::site::build::MANIFEST;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// One line about the files of one build, so that a growth is seen.
pub fn sizes(out: &Path, files: &[String]) -> String {
    let mut pages = 0usize;
    let mut all = 0u64;
    let mut search = 0u64;
    let mut biggest = (0u64, "");
    for file in files {
        let size = fs::metadata(out.join(file)).map_or(0, |m| m.len());
        all += size;
        if file.starts_with("search/") || file.contains("/search") {
            search += size;
        }
        if file.ends_with(".html") {
            pages += 1;
            if size > biggest.0 {
                biggest = (size, file);
            }
        }
    }
    format!(
        "size: {pages} HTML files, {} in all, search data {}, biggest page {} ({})",
        human(all),
        human(search),
        human(biggest.0),
        biggest.1
    )
}

fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        b => format!("{:.1} KB", b as f64 / 1e3),
    }
}

/// The archive must not be a part of what it packs.
pub fn check_place(file: &Path, site: &Path) -> Result<(), String> {
    let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if absolute(file).starts_with(absolute(site)) {
        return Err(format!(
            "--archive {}: put the file outside the site folder",
            file.display()
        ));
    }
    Ok(())
}

/// Packs the folder. Equal files give equal bytes: sorted names and no time of the computer.
pub fn write(site: &Path, file: &Path) -> Result<usize, String> {
    let mut names = Vec::new();
    collect(site, "", &mut names)?;
    names.sort();
    let fail = |e: &dyn std::fmt::Display| format!("write {}: {e}", file.display());
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|e| fail(&e))?;
    }
    // A reader never sees half a file.
    let part = PathBuf::from(format!("{}.part", file.display()));
    let mut zip = zip::ZipWriter::new(fs::File::create(&part).map_err(|e| fail(&e))?);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for name in &names {
        zip.start_file(name.as_str(), options)
            .map_err(|e| fail(&e))?;
        let bytes = fs::read(site.join(name)).map_err(|e| fail(&e))?;
        zip.write_all(&bytes).map_err(|e| fail(&e))?;
    }
    zip.finish().map_err(|e| fail(&e))?;
    fs::rename(&part, file).map_err(|e| fail(&e))?;
    Ok(names.len())
}

/// The files of the site. Links and the list of the last build are not packed.
fn collect(folder: &Path, prefix: &str, names: &mut Vec<String>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("read {}: {e}", folder.display());
    for entry in fs::read_dir(folder).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let kind = entry.file_type().map_err(fail)?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if kind.is_dir() {
            collect(&entry.path(), &format!("{name}/"), names)?;
        } else if kind.is_file() && entry.file_name() != MANIFEST {
            names.push(name);
        }
    }
    Ok(())
}
