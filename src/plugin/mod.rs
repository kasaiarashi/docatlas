//! External extractor programs. Contract: docs/design/plugin-protocol.md. Owner: lane `extract`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::Plugin;
use crate::extract::RawImport;
use crate::index::merge::IndexedFile;
use crate::symbols::{Access, Parameter, SourceLocation, Symbol, SymbolKind};

/// Protocol version spoken by this docatlas binary.
pub const PROTOCOL_VERSION: u32 = 1;

/// Maximum bytes accepted from a plugin's stdout (256 MiB).
pub const MAX_STDOUT_BYTES: usize = 256 * 1024 * 1024;

/// Maximum number of non-empty stderr lines kept for error messages.
const STDERR_TAIL_LINES: usize = 20;

/// Maximum bytes kept in the rolling stderr tail buffer (16 KiB).
const STDERR_TAIL_MAX_BYTES: usize = 16 * 1024;

/// Sleep interval for polling `Child::try_wait`.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// One source file sent to a plugin, paired with its resolved audience overrides.
#[derive(Debug, Clone)]
pub struct PluginInputFile {
    pub path: String,
    pub header: String,
    pub module: String,
    pub default_audience: String,
    pub forced_audience: Option<String>,
}

/// Validated, default-filled output of one plugin invocation ready for `src/index/merge.rs`.
#[derive(Debug)]
pub struct PluginOutput {
    pub files: Vec<IndexedFile>,
    pub symbols: Vec<Symbol>,
}

#[derive(Serialize)]
struct PluginRequest<'a> {
    protocol_version: u32,
    language: &'a str,
    options: &'a BTreeMap<String, String>,
    files: Vec<RequestFile<'a>>,
}

#[derive(Serialize)]
struct RequestFile<'a> {
    path: &'a str,
    header: &'a str,
    module: &'a str,
}

#[derive(Deserialize)]
struct RawPluginResponse {
    protocol_version: u32,
    #[serde(default)]
    files: Vec<RawPluginFile>,
    #[serde(default)]
    symbols: Vec<RawPluginSymbol>,
    #[serde(default)]
    diagnostics: Vec<RawDiagnostic>,
}

#[derive(Deserialize)]
struct RawPluginFile {
    path: String,
    #[serde(default)]
    imports: Vec<RawPluginImport>,
}

#[derive(Deserialize)]
struct RawPluginImport {
    target: String,
}

#[derive(Deserialize)]
struct RawDiagnostic {
    severity: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    line: Option<u32>,
    message: String,
}

#[derive(Deserialize)]
struct RawPluginSymbol {
    id: String,
    kind: String,
    #[serde(default)]
    kind_label: Option<String>,
    name: String,
    qualified_name: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    module: Option<String>,
    #[serde(default)]
    header: Option<String>,
    source: SourceLocation,
    signature: String,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    audience: Option<String>,
    #[serde(default)]
    access: Option<String>,
    #[serde(default)]
    is_definition: Option<bool>,
    #[serde(default)]
    enclosing_type: Option<String>,
    #[serde(default)]
    template_parameters: Vec<String>,
    #[serde(default)]
    parameters: Vec<Parameter>,
    #[serde(default)]
    return_type: Option<String>,
    #[serde(default)]
    bases: Vec<String>,
    #[serde(default)]
    deprecated: Option<String>,
    #[serde(default)]
    members: Vec<RawPluginSymbol>,
}

enum StdoutOutcome {
    Ok(Vec<u8>),
    LimitExceeded,
    IoError(String),
}

/// Finds the unique `[[plugin]]` configured for `lang` (case-insensitive).
pub fn find_plugin<'a>(plugins: &'a [Plugin], lang: &str) -> Result<Option<&'a Plugin>, String> {
    let mut found: Option<&Plugin> = None;
    for p in plugins {
        if p.language.trim().eq_ignore_ascii_case(lang) {
            if found.is_some() {
                return Err(format!(
                    "duplicate [[plugin]] configuration for language \"{lang}\""
                ));
            }
            found = Some(p);
        }
    }
    Ok(found)
}

/// Runs a plugin process with a caller-specified stdout byte limit (default: [`MAX_STDOUT_BYTES`]).
pub fn run_with_stdout_limit(
    plugin: &Plugin,
    language: &str,
    base_dir: &Path,
    files: &[PluginInputFile],
    audience_levels: &[String],
    max_stdout_bytes: usize,
) -> Result<PluginOutput, String> {
    if plugin.command.is_empty() {
        return Err(format!("plugin \"{language}\": command is empty"));
    }
    let program = &plugin.command[0];
    let resolved = resolve_program(language, program, base_dir)?;

    let request = PluginRequest {
        protocol_version: PROTOCOL_VERSION,
        language,
        options: &plugin.options,
        files: files
            .iter()
            .map(|f| RequestFile {
                path: f.path.as_str(),
                header: f.header.as_str(),
                module: f.module.as_str(),
            })
            .collect(),
    };
    let request_bytes = serde_json::to_vec(&request)
        .map_err(|e| format!("plugin \"{language}\": serialize request: {e}"))?;

    let mut cmd = Command::new(&resolved);
    cmd.args(&plugin.command[1..])
        .arg("extract")
        .current_dir(base_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Err(format_spawn_error(language, program, &resolved, e));
        }
    };

    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| format!("plugin \"{language}\": failed to open stdin pipe"))?;
    let child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("plugin \"{language}\": failed to open stdout pipe"))?;
    let child_stderr = child
        .stderr
        .take()
        .ok_or_else(|| format!("plugin \"{language}\": failed to open stderr pipe"))?;

    let stdin_handle = thread::spawn(move || {
        // Ignore broken pipe: the plugin may exit early (e.g. exit code 3) or be stopped on error.
        let _ = child_stdin.write_all(&request_bytes);
        let _ = child_stdin.flush();
    });

    let stdout_exceeded = Arc::new(AtomicBool::new(false));
    let stdout_exceeded_reader = Arc::clone(&stdout_exceeded);
    let stdout_handle = thread::spawn(move || {
        read_stdout_bounded(child_stdout, max_stdout_bytes, &stdout_exceeded_reader)
    });

    let stderr_handle = thread::spawn(move || forward_and_tail_stderr(child_stderr));

    let timeout = Duration::from_secs(plugin.timeout_seconds);
    let start = Instant::now();
    let mut timed_out = false;
    let mut killed_for_stdout = false;

    let wait_result = loop {
        if stdout_exceeded.load(Ordering::SeqCst) {
            killed_for_stdout = true;
            let _ = child.kill();
            break child.wait();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait();
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e);
            }
        }
    };

    // A program that the plugin started can outlive it and hold the pipes open, so a stopped plugin
    // must not wait for the readers.
    if timed_out {
        return Err(format!(
            "plugin \"{language}\": timed out after {}s and was stopped",
            plugin.timeout_seconds
        ));
    }
    if killed_for_stdout {
        return Err(format!(
            "plugin \"{language}\": stdout exceeded limit of {max_stdout_bytes} bytes and was stopped"
        ));
    }

    let _ = stdin_handle.join();
    let stdout_outcome = stdout_handle
        .join()
        .unwrap_or_else(|_| StdoutOutcome::IoError("stdout reader thread panicked".into()));
    let stderr_tail = stderr_handle.join().unwrap_or_default();

    if stdout_exceeded.load(Ordering::SeqCst)
        || matches!(stdout_outcome, StdoutOutcome::LimitExceeded)
    {
        return Err(format!(
            "plugin \"{language}\": stdout exceeded limit of {max_stdout_bytes} bytes and was stopped"
        ));
    }

    let status = wait_result
        .map_err(|e| format!("plugin \"{language}\": failed waiting for process: {e}"))?;

    match status.code() {
        Some(0) => {}
        Some(3) => {
            return Err(format!(
                "plugin \"{language}\": does not support protocol_version {PROTOCOL_VERSION} (exited with code 3)"
            ));
        }
        Some(code) => {
            return Err(format_exit_error(language, code, &stderr_tail));
        }
        None => {
            return Err(format_signal_error(language, &stderr_tail));
        }
    }

    let stdout_bytes = match stdout_outcome {
        StdoutOutcome::Ok(bytes) => bytes,
        StdoutOutcome::LimitExceeded => {
            return Err(format!(
                "plugin \"{language}\": stdout exceeded limit of {max_stdout_bytes} bytes and was stopped"
            ));
        }
        StdoutOutcome::IoError(e) => {
            return Err(format!("plugin \"{language}\": failed reading stdout: {e}"));
        }
    };

    parse_and_validate(language, &stdout_bytes, files, audience_levels)
}

fn read_stdout_bounded<R: Read>(
    mut reader: R,
    max_bytes: usize,
    exceeded: &AtomicBool,
) -> StdoutOutcome {
    let mut out = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return StdoutOutcome::Ok(out),
            Ok(n) => {
                if out.len().saturating_add(n) > max_bytes {
                    exceeded.store(true, Ordering::SeqCst);
                    return StdoutOutcome::LimitExceeded;
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return StdoutOutcome::IoError(e.to_string()),
        }
    }
}

fn forward_and_tail_stderr<R: Read>(mut reader: R) -> Vec<String> {
    let mut tail: VecDeque<u8> = VecDeque::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut stderr = io::stderr();
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let slice = &chunk[..n];
                let _ = stderr.write_all(slice);
                if n >= STDERR_TAIL_MAX_BYTES {
                    tail.clear();
                    tail.extend(&slice[n - STDERR_TAIL_MAX_BYTES..]);
                } else {
                    let overflow = (tail.len() + n).saturating_sub(STDERR_TAIL_MAX_BYTES);
                    if overflow > 0 {
                        tail.drain(..overflow);
                    }
                    tail.extend(slice);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = stderr.flush();
    let bytes: Vec<u8> = tail.into_iter().collect();
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .map(String::from)
        .collect();
    if lines.len() > STDERR_TAIL_LINES {
        lines[lines.len() - STDERR_TAIL_LINES..].to_vec()
    } else {
        lines
    }
}

fn format_exit_error(language: &str, code: i32, stderr_tail: &[String]) -> String {
    if stderr_tail.is_empty() {
        format!("plugin \"{language}\": exited with code {code}")
    } else {
        format!(
            "plugin \"{language}\": exited with code {code}\n{}",
            stderr_tail.join("\n")
        )
    }
}

fn format_signal_error(language: &str, stderr_tail: &[String]) -> String {
    if stderr_tail.is_empty() {
        format!("plugin \"{language}\": terminated by signal")
    } else {
        format!(
            "plugin \"{language}\": terminated by signal\n{}",
            stderr_tail.join("\n")
        )
    }
}

fn resolve_program(language: &str, program: &str, base_dir: &Path) -> Result<PathBuf, String> {
    if program.trim().is_empty() {
        return Err(format!("plugin \"{language}\": command program is empty"));
    }
    if cfg!(windows) && is_windows_batch_name(program) {
        return Err(format!(
            "plugin \"{language}\": Windows batch script \"{program}\" is not supported because docatlas starts plugins without a shell; invoke the executable or interpreter directly (for example [\"python\", \"plugin.py\"])"
        ));
    }
    let has_sep = program.contains('/') || (cfg!(windows) && program.contains('\\'));
    if has_sep {
        let p = Path::new(program);
        if p.is_absolute() {
            Ok(p.to_path_buf())
        } else {
            Ok(base_dir.join(p))
        }
    } else {
        Ok(PathBuf::from(program))
    }
}

fn is_windows_batch_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".cmd") || lower.ends_with(".bat")
}

fn format_spawn_error(language: &str, program: &str, resolved: &Path, err: io::Error) -> String {
    #[cfg(windows)]
    if err.kind() == io::ErrorKind::NotFound && !program.contains('/') && !program.contains('\\') {
        if let Some(batch) = find_windows_batch_on_path(program) {
            return format!(
                "plugin \"{language}\": found Windows batch script \"{}\" on PATH, which is not supported because docatlas starts plugins without a shell; invoke the executable or interpreter directly",
                batch.display()
            );
        }
    }
    if resolved != Path::new(program) {
        format!(
            "plugin \"{language}\": failed to start \"{program}\" ({}): {err}",
            resolved.display()
        )
    } else {
        format!("plugin \"{language}\": failed to start \"{program}\": {err}")
    }
}

#[cfg(windows)]
fn find_windows_batch_on_path(program: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for ext in ["cmd", "bat"] {
            let candidate = dir.join(format!("{program}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn parse_and_validate(
    language: &str,
    stdout_bytes: &[u8],
    request_files: &[PluginInputFile],
    audience_levels: &[String],
) -> Result<PluginOutput, String> {
    let text = std::str::from_utf8(stdout_bytes)
        .map_err(|e| format!("plugin \"{language}\": stdout is not valid UTF-8: {e}"))?;
    if text.starts_with('\u{feff}') {
        return Err(format!(
            "plugin \"{language}\": stdout must be UTF-8 without BOM"
        ));
    }
    let response: RawPluginResponse = serde_json::from_str(text)
        .map_err(|e| format!("plugin \"{language}\": invalid JSON response: {e}"))?;

    if response.protocol_version != PROTOCOL_VERSION {
        return Err(format!(
            "plugin \"{language}\": unsupported protocol_version {} (expected {PROTOCOL_VERSION})",
            response.protocol_version
        ));
    }

    let file_map: HashMap<&str, &PluginInputFile> =
        request_files.iter().map(|f| (f.path.as_str(), f)).collect();

    // Collect per-file imports from response.files, checking every path was in the request.
    let mut imports_by_file: HashMap<String, Vec<RawImport>> = HashMap::new();
    for rf in response.files {
        if !file_map.contains_key(rf.path.as_str()) {
            return Err(format!(
                "plugin \"{language}\": files entry \"{}\": file was not in the request",
                rf.path
            ));
        }
        let entry = imports_by_file.entry(rf.path).or_default();
        for imp in rf.imports {
            if !imp.target.is_empty() {
                entry.push(RawImport {
                    target: imp.target,
                    is_system: false,
                });
            }
        }
    }

    // Build IndexedFile list for every requested file (even files without symbols or imports).
    let indexed_files: Vec<IndexedFile> = request_files
        .iter()
        .map(|f| IndexedFile {
            path: f.path.clone(),
            header: f.header.clone(),
            language: language.to_string(),
            module: f.module.clone(),
            imports: imports_by_file.remove(&f.path).unwrap_or_default(),
        })
        .collect();

    // First pass: validate and convert top-level symbols (and their members).
    let mut symbols: Vec<Symbol> = Vec::with_capacity(response.symbols.len());
    let mut top_level_audiences: HashMap<String, String> = HashMap::new();
    let mut nested_needs_enclosing_audience: Vec<(usize, String)> = Vec::new();

    for (idx, raw) in response.symbols.into_iter().enumerate() {
        let had_explicit_audience = raw.audience.as_deref().is_some_and(|a| !a.is_empty());
        let sym = convert_symbol(language, raw, None, &file_map, audience_levels, idx)?;
        let file_info = file_map[sym.source.file.as_str()];
        if sym.enclosing_type.is_empty() {
            top_level_audiences
                .entry(sym.qualified_name.clone())
                .or_insert_with(|| sym.audience.clone());
        } else if !had_explicit_audience && file_info.forced_audience.is_none() {
            nested_needs_enclosing_audience.push((symbols.len(), sym.enclosing_type.clone()));
        }
        symbols.push(sym);
    }

    // If a nested type omitted audience (and had no force override), inherit its enclosing type's audience.
    for (sym_idx, enclosing) in nested_needs_enclosing_audience {
        if let Some(enclosing_aud) = top_level_audiences.get(&enclosing) {
            symbols[sym_idx].audience = enclosing_aud.clone();
        }
    }

    // Process diagnostics after structural validation.
    let mut error_messages = Vec::new();
    for diag in response.diagnostics {
        let loc = match (diag.file.as_str(), diag.line) {
            ("", _) => String::new(),
            (f, Some(l)) => format!("{f}:{l}: "),
            (f, None) => format!("{f}: "),
        };
        match diag.severity.as_str() {
            "warning" => {
                eprintln!("warn: plugin \"{language}\": {loc}{}", diag.message);
            }
            "error" => {
                let line = format!("plugin \"{language}\": {loc}{}", diag.message);
                eprintln!("error: {line}");
                error_messages.push(line);
            }
            other => {
                return Err(format!(
                    "plugin \"{language}\": unknown diagnostic severity \"{other}\" (expected \"warning\" or \"error\")"
                ));
            }
        }
    }

    if !error_messages.is_empty() {
        return Err(format!(
            "plugin \"{language}\": reported {} error diagnostic(s)",
            error_messages.len()
        ));
    }

    Ok(PluginOutput {
        files: indexed_files,
        symbols,
    })
}

fn convert_symbol(
    plugin_language: &str,
    raw: RawPluginSymbol,
    enclosing_audience: Option<&str>,
    file_map: &HashMap<&str, &PluginInputFile>,
    audience_levels: &[String],
    index: usize,
) -> Result<Symbol, String> {
    let label = if !raw.id.is_empty() {
        raw.id.clone()
    } else if !raw.qualified_name.is_empty() {
        raw.qualified_name.clone()
    } else if !raw.name.is_empty() {
        raw.name.clone()
    } else {
        format!("#{index}")
    };

    let err = |reason: String| -> String {
        format!("plugin \"{plugin_language}\": symbol \"{label}\": {reason}")
    };

    let kind = parse_symbol_kind(&raw.kind)
        .ok_or_else(|| err(format!("unknown kind \"{}\"", raw.kind)))?;

    let access = match raw.access.as_deref() {
        None | Some("") => Access::Public,
        Some(a) => parse_access(a).ok_or_else(|| err(format!("unknown access \"{a}\"")))?,
    };

    let file_info = file_map.get(raw.source.file.as_str()).ok_or_else(|| {
        err(format!(
            "source file \"{}\" was not in the request",
            raw.source.file
        ))
    })?;

    // Validate explicit audience before applying overrides so bad plugin output never hides behind force.
    let explicit_audience = match raw.audience.as_deref() {
        None | Some("") => None,
        Some(a) => {
            if !audience_levels.iter().any(|lvl| lvl == a) {
                return Err(err(format!(
                    "unknown audience \"{a}\" (expected one of: {})",
                    audience_levels.join(", ")
                )));
            }
            Some(a)
        }
    };

    let resolved_audience = if let Some(forced) = file_info.forced_audience.as_deref() {
        forced.to_string()
    } else if let Some(explicit) = explicit_audience {
        explicit.to_string()
    } else if let Some(parent_aud) = enclosing_audience {
        parent_aud.to_string()
    } else {
        file_info.default_audience.clone()
    };

    if raw.qualified_name.trim().is_empty() {
        return Err(err("qualified_name is empty".into()));
    }

    if enclosing_audience.is_some() && !raw.members.is_empty() {
        return Err(err("members cannot have nested members".into()));
    }

    let language = match raw.language.as_deref() {
        Some(l) if !l.is_empty() => l.to_string(),
        _ => plugin_language.to_string(),
    };
    let module = match raw.module.as_deref() {
        Some(m) if !m.is_empty() => m.to_string(),
        _ => file_info.module.clone(),
    };
    let header = match raw.header.as_deref() {
        Some(h) if !h.is_empty() => h.to_string(),
        _ => file_info.header.clone(),
    };

    let mut members = Vec::with_capacity(raw.members.len());
    for (m_idx, raw_member) in raw.members.into_iter().enumerate() {
        members.push(convert_symbol(
            plugin_language,
            raw_member,
            Some(&resolved_audience),
            file_map,
            audience_levels,
            m_idx,
        )?);
    }

    let symbol = Symbol {
        id: raw.id,
        kind,
        kind_label: raw.kind_label,
        name: raw.name,
        qualified_name: raw.qualified_name,
        language,
        module,
        header,
        source: raw.source,
        signature: raw.signature,
        comment: raw.comment.unwrap_or_default(),
        audience: resolved_audience,
        access,
        is_definition: raw.is_definition.unwrap_or(true),
        enclosing_type: raw.enclosing_type.unwrap_or_default(),
        template_parameters: raw.template_parameters,
        parameters: raw.parameters,
        return_type: raw.return_type,
        bases: raw.bases,
        deprecated: raw.deprecated,
        members,
    };

    if !symbol.has_valid_id() {
        return Err(err(format!(
            "invalid id {:?} (must be non-empty, single-line, and not contain \"-->\")",
            symbol.id
        )));
    }

    if enclosing_audience.is_none()
        && symbol.kind == SymbolKind::Function
        && symbol.id == symbol.qualified_name
    {
        return Err(err(format!(
            "invalid id {:?}: free function id must include parameter types in parentheses (e.g. \"{}()\")",
            symbol.id, symbol.qualified_name
        )));
    }

    Ok(symbol)
}

fn parse_symbol_kind(s: &str) -> Option<SymbolKind> {
    Some(match s {
        "class" => SymbolKind::Class,
        "struct" => SymbolKind::Struct,
        "union" => SymbolKind::Union,
        "enum" => SymbolKind::Enum,
        "interface" => SymbolKind::Interface,
        "trait" => SymbolKind::Trait,
        "module" => SymbolKind::Module,
        "function_group" => SymbolKind::FunctionGroup,
        "function" => SymbolKind::Function,
        "method" => SymbolKind::Method,
        "field" => SymbolKind::Field,
        "property" => SymbolKind::Property,
        "event" => SymbolKind::Event,
        "enumerator" => SymbolKind::Enumerator,
        "alias" => SymbolKind::Alias,
        "constant" => SymbolKind::Constant,
        "variable" => SymbolKind::Variable,
        "concept" => SymbolKind::Concept,
        "macro" => SymbolKind::Macro,
        "other" => SymbolKind::Other,
        _ => return None,
    })
}

fn parse_access(s: &str) -> Option<Access> {
    Some(match s {
        "public" => Access::Public,
        "protected" => Access::Protected,
        "internal" => Access::Internal,
        "private" => Access::Private,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        eprintln!("skipping plugin unit test: python3/python not found");
        None
    }

    #[test]
    fn rejects_windows_batch_names() {
        assert!(is_windows_batch_name("plugin.cmd"));
        assert!(is_windows_batch_name("plugins/extract.BAT"));
        assert!(!is_windows_batch_name("plugins/extract.py"));
        assert!(!is_windows_batch_name("python"));

        #[cfg(windows)]
        {
            let err = resolve_program("demo", "plugins/run.cmd", Path::new("C:/proj")).unwrap_err();
            assert!(err.contains("demo"), "{err}");
            assert!(err.contains("without a shell"), "{err}");

            let err = resolve_program("demo", "tool.BAT", Path::new("C:/proj")).unwrap_err();
            assert!(err.contains("demo"), "{err}");
            assert!(err.contains("without a shell"), "{err}");
        }
    }

    #[test]
    fn resolves_program_with_slash_relative_to_base_dir() {
        let base = Path::new("project_dir");
        assert_eq!(
            resolve_program("demo", "plugins/extract.py", base).unwrap(),
            base.join("plugins/extract.py")
        );
        assert_eq!(
            resolve_program("demo", "python", base).unwrap(),
            PathBuf::from("python")
        );
    }

    #[test]
    fn stdout_limit_stops_plugin_and_keeps_old_index_unchanged() {
        let Some(python) = find_python() else {
            return;
        };
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let script = manifest.join("tests/fixtures/plugins/flood_stdout.py");

        let dir = std::env::temp_dir().join(format!(
            "docatlas-plugin-stdout-limit-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".docatlas")).unwrap();
        std::fs::write(dir.join("src/a.demo"), "fn hello()\n").unwrap();

        let sentinel = "{\"schema_version\": 1, \"sentinel\": true}\n";
        let old_index = dir.join(".docatlas/symbols.json");
        std::fs::write(&old_index, sentinel).unwrap();

        let script_str = script.to_string_lossy().replace('\\', "/");
        let cfg = format!(
            "[[plugin]]\nlanguage = \"demo\"\ncommand = [\"{python}\", \"{script_str}\"]\ntimeout_seconds = 10\n\n[plugin.options]\nbytes = \"262144\"\n\n[[source]]\nlanguage = \"demo\"\nroot = \"src\"\ninclude = [\"**/*.demo\"]\n"
        );
        let cfg_path = dir.join("docatlas.toml");
        std::fs::write(&cfg_path, cfg).unwrap();

        let args = crate::index::IndexArgs {
            strict: false,
            lang: None,
            plugin: None,
            out: None,
            config: Some(cfg_path),
        };
        let err = crate::index::execute_with_stdout_limit(None, &args, 4096).unwrap_err();
        assert!(err.contains("demo"), "{err}");
        assert!(err.contains("4096"), "{err}");
        assert_eq!(std::fs::read_to_string(&old_index).unwrap(), sentinel);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
