//! `docatlas update`: replace the running binary with a GitHub release.
//! The release archive is verified against its published SHA-256 before it is installed.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

const REPO: &str = "kasaiarashi/docatlas";
const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// Release target of this build, or `None` when no release binary exists for this platform.
pub fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        _ => None,
    }
}

/// Parse `v1.2.3`, `1.2.3`, `1.2.3-rc1` into numbers. Pre-release and build suffixes are ignored.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let core = s.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut p = core.split('.');
    let v = (
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
    );
    if p.next().is_some() {
        return None;
    }
    Some(v)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(concat!("docatlas/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(60))
        .build()
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let resp = agent()
        .get(url)
        .call()
        .map_err(|e| format!("download failed ({url}): {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_DOWNLOAD)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read failed ({url}): {e}"))?;
    Ok(buf)
}

/// Extract the file named `bin_name` from a `.tar.gz` or `.zip` archive.
pub fn extract_binary(archive: &[u8], is_zip: bool, bin_name: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    if is_zip {
        let mut z =
            zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| e.to_string())?;
        for i in 0..z.len() {
            let mut f = z.by_index(i).map_err(|e| e.to_string())?;
            if f.name().rsplit('/').next() == Some(bin_name) {
                f.read_to_end(&mut out).map_err(|e| e.to_string())?;
                return Ok(out);
            }
        }
    } else {
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(archive));
        for e in t.entries().map_err(|e| e.to_string())? {
            let mut e = e.map_err(|e| e.to_string())?;
            let p = e.path().map_err(|e| e.to_string())?.to_path_buf();
            if p.file_name().and_then(|n| n.to_str()) == Some(bin_name) {
                e.read_to_end(&mut out).map_err(|e| e.to_string())?;
                return Ok(out);
            }
        }
    }
    Err(format!("`{bin_name}` not found in the archive"))
}

/// Writes `bin` into `dir` by way of a second name, so that no half file can be run.
fn install_into(dir: &Path, name: &str, bin: &[u8]) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| format!("cannot write into {}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    let new = dir.join(format!(".{name}.new"));
    std::fs::write(&new, bin).map_err(fail)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).map_err(fail)?;
    }
    let path = dir.join(name);
    std::fs::rename(&new, &path).map_err(fail)?;
    Ok(path)
}

pub fn run(
    check: bool,
    version: Option<String>,
    dir: Option<&Path>,
    pin: Option<&str>,
) -> Result<String, String> {
    let current = env!("CARGO_PKG_VERSION");
    let url = match &version {
        Some(v) => {
            let tag = format!("v{}", v.trim_start_matches('v'));
            format!("https://api.github.com/repos/{REPO}/releases/tags/{tag}")
        }
        None => format!("https://api.github.com/repos/{REPO}/releases/latest"),
    };
    let body = agent()
        .get(&url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("cannot read the release ({url}): {e}"))?
        .into_string()
        .map_err(|e| e.to_string())?;
    let rel: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tag = rel["tag_name"]
        .as_str()
        .ok_or("release has no tag_name")?
        .to_string();

    // A folder of its own gets the release also when this binary has that version.
    if version.is_none() && dir.is_none() {
        let (new, cur) = (parse_version(&tag), parse_version(current));
        if new.is_none() || cur.is_none() {
            return Err(format!(
                "cannot compare versions: latest {tag}, current {current}"
            ));
        }
        if new <= cur {
            return Ok(format!(
                "docatlas {current} is up to date (latest release: {tag})."
            ));
        }
    }
    if check {
        return Ok(format!(
            "Update available: {current} -> {tag}. Run `docatlas update`."
        ));
    }

    let target = target().ok_or_else(|| {
        format!(
            "no release binary for {}/{}. Build from source: cargo install --git https://github.com/{REPO} docatlas",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let is_zip = target.contains("windows");
    let asset = format!(
        "docatlas-{tag}-{target}.{}",
        if is_zip { "zip" } else { "tar.gz" }
    );
    let find = |name: &str| {
        rel["assets"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(name)))
            .and_then(|x| x["browser_download_url"].as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("release {tag} has no asset `{name}`"))
    };
    let archive = download(&find(&asset)?)?;
    let sum_file =
        String::from_utf8_lossy(&download(&find(&format!("{asset}.sha256"))?)?).to_string();
    let want = sum_file
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_lowercase();
    // The published file can change with its archive; the pin of the caller cannot.
    if let Some(pin) = pin {
        if !pin.trim().eq_ignore_ascii_case(&want) {
            return Err(format!(
                "{asset}: the release has SHA-256 {want}, not the pinned {}. Nothing was installed.",
                pin.trim()
            ));
        }
    }
    let got: String = Sha256::digest(&archive)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if want != got {
        return Err(format!(
            "checksum mismatch for {asset}: expected {want}, got {got}. Nothing was installed."
        ));
    }

    let bin_name = if is_zip { "docatlas.exe" } else { "docatlas" };
    let bin = extract_binary(&archive, is_zip, bin_name)?;
    if let Some(dir) = dir {
        let path = install_into(dir, bin_name, &bin)?;
        return Ok(format!("Installed docatlas {tag} in {}.", path.display()));
    }
    let tmp =
        std::env::temp_dir().join(format!("docatlas-update-{}-{bin_name}", std::process::id()));
    std::fs::write(&tmp, &bin).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    let result = self_replace::self_replace(&tmp).map_err(|e| {
        format!(
            "cannot replace the running binary (permission? installed by a package manager?): {e}"
        )
    });
    let _ = std::fs::remove_file(&tmp);
    result?;
    Ok(format!("Updated docatlas {current} -> {tag}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10.0-rc1"), Some((0, 10, 0)));
        assert!(parse_version("1.2").is_none());
        assert!(parse_version("1.2.3.4").is_none());
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
    }

    #[test]
    fn installs_into_a_folder_and_replaces_the_old_file() {
        let dir = std::env::temp_dir().join(format!("docatlas-into-{}", std::process::id()));
        for bytes in [b"one", b"two"] {
            let path = install_into(&dir, "docatlas", bytes).unwrap();
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extracts_from_tar_gz() {
        let mut tarb = tar::Builder::new(Vec::new());
        let data = b"binary";
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        tarb.append_data(&mut h, "docatlas-v1-x/docatlas", &data[..])
            .unwrap();
        let raw = tarb.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &raw).unwrap();
        let bytes = gz.finish().unwrap();
        assert_eq!(
            extract_binary(&bytes, false, "docatlas").unwrap(),
            b"binary"
        );
        assert!(extract_binary(&bytes, false, "missing").is_err());
    }
}
