//! `docatlas serve-site`: the files of one folder over HTTP, for this computer only.
//! It reads and never writes. Only GET and HEAD, one request per connection.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const MAX_HEADER_BYTES: u64 = 16 * 1024;
const MAX_CONNECTIONS: usize = 64;

#[derive(clap::Args, Debug)]
pub struct ServeSiteArgs {
    /// The folder of the site.
    #[arg(long)]
    pub dir: PathBuf,
    /// The port. 0 takes a free one.
    #[arg(long, default_value_t = 0)]
    pub port: u16,
    /// End when the process with this id ends.
    #[arg(long)]
    pub parent_pid: Option<u32>,
}

pub fn run(args: &ServeSiteArgs) -> ExitCode {
    match serve(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn serve(args: &ServeSiteArgs) -> Result<(), String> {
    let root = fs::canonicalize(&args.dir)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| format!("no folder {}", args.dir.display()))?;
    if let Some(pid) = args.parent_pid {
        parent::watch(pid)?;
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, args.port))
        .map_err(|e| format!("cannot listen on 127.0.0.1:{}: {e}", args.port))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    // The one line of stdout: a caller reads the address from it.
    let mut stdout = std::io::stdout();
    writeln!(stdout, "http://127.0.0.1:{port}/")
        .and_then(|()| stdout.flush())
        .map_err(|e| format!("write stdout: {e}"))?;
    let root = Arc::new(root);
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (root, open) = (root.clone(), open.clone());
        std::thread::spawn(move || {
            // A browser can close a connection at any time.
            let _ = answer(stream, &root, port);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}

fn answer(mut stream: TcpStream, root: &Path, port: u16) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut lines = BufReader::new((&stream).take(MAX_HEADER_BYTES)).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let mut host = String::new();
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_ascii_lowercase();
            }
        }
    }
    let mut parts = request.split(' ');
    let (method, target) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    // Another name that points to this computer would let a foreign page read the site.
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return refuse(&mut stream, "403 Forbidden");
    }
    if method != "GET" && method != "HEAD" {
        return refuse(&mut stream, "405 Method Not Allowed");
    }
    let Some(path) = resolve(root, target) else {
        return refuse(&mut stream, "404 Not Found");
    };
    let mut file = File::open(&path)?;
    let length = file.metadata()?.len();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {length}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        content_type(&path)
    )?;
    if method == "GET" {
        std::io::copy(&mut file, &mut stream)?;
    }
    Ok(())
}

fn refuse(stream: &mut TcpStream, status: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{status}",
        status.len()
    )
}

/// The file that a request names, only when it is really below `root`. `root` is canonical.
fn resolve(root: &Path, target: &str) -> Option<PathBuf> {
    let path = target.split(['?', '#']).next()?.strip_prefix('/')?;
    let path = decode(path)?;
    // `\` and `:` name other places on Windows.
    if path.starts_with('/') || path.contains(['\\', ':', '\0']) {
        return None;
    }
    if path.split('/').any(|part| part == "..") {
        return None;
    }
    // Part by part: a canonical path of Windows does not take `/` for a separator.
    let mut file = root.to_path_buf();
    file.extend(path.split('/').filter(|part| !part.is_empty()));
    // A folder has no list, only its index.html, and only with the slash: else links break.
    if path.is_empty() || path.ends_with('/') {
        file.push("index.html");
    }
    // Follows links, so a link that leaves the folder is seen here.
    let real = fs::canonicalize(file).ok()?;
    (real.starts_with(root) && real.is_file()).then_some(real)
}

fn decode(path: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        if b == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(b);
            rest = tail;
        }
    }
    String::from_utf8(bytes).ok()
}

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "xml" => "application/xml",
        "txt" | "md" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Ends this process when another one ends.
mod parent {
    use std::time::Duration;

    #[cfg(unix)]
    pub fn watch(pid: u32) -> Result<(), String> {
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        const EPERM: i32 = 1;
        let pid = i32::try_from(pid)
            .ok()
            .filter(|p| *p > 0)
            .ok_or("--parent-pid: not a process id")?;
        // Signal 0 sends nothing. A process of another user answers with EPERM.
        let alive = move || {
            // SAFETY: `kill` takes two integers and touches no memory of this process.
            let sent = unsafe { kill(pid, 0) } == 0;
            sent || std::io::Error::last_os_error().raw_os_error() == Some(EPERM)
        };
        if !alive() {
            return Err(format!("--parent-pid: there is no process {pid}"));
        }
        std::thread::spawn(move || {
            while alive() {
                std::thread::sleep(Duration::from_millis(500));
            }
            std::process::exit(0);
        });
        Ok(())
    }

    #[cfg(windows)]
    pub fn watch(pid: u32) -> Result<(), String> {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        }
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const INFINITE: u32 = u32::MAX;
        // SAFETY: plain values in, a handle or null out.
        let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return Err(format!("--parent-pid: cannot watch the process {pid}"));
        }
        let handle = handle as usize;
        std::thread::spawn(move || {
            // The handle stays with this one process, also when its id is used again.
            // SAFETY: the handle is open and nothing closes it.
            unsafe { WaitForSingleObject(handle as *mut c_void, INFINITE) };
            std::process::exit(0);
        });
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn watch(_pid: u32) -> Result<(), String> {
        let _ = Duration::ZERO;
        Err("--parent-pid is not supported on this system".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_below_the_folder_are_found() {
        let base = std::env::temp_dir().join(format!("docatlas-serve-{}", std::process::id()));
        fs::create_dir_all(base.join("site/sub")).unwrap();
        for file in ["secret.txt", "site/index.html", "site/sub/a b.html"] {
            fs::write(base.join(file), "x").unwrap();
        }
        let root = fs::canonicalize(base.join("site")).unwrap();
        for good in ["/", "/index.html?q=1", "/sub/a%20b.html"] {
            assert!(resolve(&root, good).is_some(), "{good}");
        }
        for bad in [
            "/sub",
            "/sub/",
            "/../secret.txt",
            "/%2e%2e/secret.txt",
            "/..%2fsecret.txt",
            "/..%5csecret.txt",
            "//etc/hosts",
            "/%2fetc/hosts",
            "/c:/x",
            "/%00",
            "/%zz",
            "index.html",
        ] {
            assert!(resolve(&root, bad).is_none(), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("secret.txt"), root.join("out.txt")).unwrap();
            assert!(resolve(&root, "/out.txt").is_none());
        }
        fs::remove_dir_all(base).unwrap();
    }
}
