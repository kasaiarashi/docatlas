//! `docatlas init`: scaffold a docs folder and register the MCP server in client configs.

use clap::ValueEnum;
use serde_json::{json, Map, Value};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ClientArg {
    /// Detect agent directories/configs in the project (falls back to `.mcp.json`).
    Auto,
    /// `.mcp.json` (Claude Code, GitHub Copilot CLI).
    Claude,
    /// `.cursor/mcp.json` (Cursor).
    Cursor,
    /// `.vscode/mcp.json` (VS Code / GitHub Copilot).
    Vscode,
    /// `.codex/config.toml` (OpenAI Codex).
    Codex,
    /// `.gemini/settings.json` (Gemini CLI).
    Gemini,
    /// `opencode.json` (OpenCode).
    Opencode,
    /// `.roo/mcp.json` (Roo Code).
    Roo,
    /// `.zed/settings.json` (Zed).
    Zed,
    /// `.kiro/settings/mcp.json` (Kiro).
    Kiro,
    /// `.agents/plugins/docatlas/mcp_config.json` (Antigravity plugin).
    Antigravity,
    /// All supported project-level clients.
    All,
}

const ALL_CLIENTS: [ClientArg; 10] = [
    ClientArg::Claude,
    ClientArg::Cursor,
    ClientArg::Vscode,
    ClientArg::Codex,
    ClientArg::Gemini,
    ClientArg::Opencode,
    ClientArg::Roo,
    ClientArg::Zed,
    ClientArg::Kiro,
    ClientArg::Antigravity,
];

impl ClientArg {
    pub fn file(self) -> &'static str {
        match self {
            ClientArg::Claude | ClientArg::Auto | ClientArg::All => ".mcp.json",
            ClientArg::Cursor => ".cursor/mcp.json",
            ClientArg::Vscode => ".vscode/mcp.json",
            ClientArg::Codex => ".codex/config.toml",
            ClientArg::Gemini => ".gemini/settings.json",
            ClientArg::Opencode => "opencode.json",
            ClientArg::Roo => ".roo/mcp.json",
            ClientArg::Zed => ".zed/settings.json",
            ClientArg::Kiro => ".kiro/settings/mcp.json",
            ClientArg::Antigravity => ".agents/plugins/docatlas/mcp_config.json",
        }
    }

    fn is_toml(self) -> bool {
        matches!(self, ClientArg::Codex)
    }

    fn uses_workspace_folder(self) -> bool {
        matches!(self, ClientArg::Cursor | ClientArg::Vscode | ClientArg::Roo)
    }

    fn uses_plugin_root(self) -> bool {
        matches!(self, ClientArg::Antigravity)
    }

    fn plugin_manifest(self) -> Option<&'static str> {
        match self {
            ClientArg::Antigravity => Some(".agents/plugins/docatlas/plugin.json"),
            _ => None,
        }
    }

    /// JSON object path that holds the server table.
    fn table_path(self) -> &'static [&'static str] {
        match self {
            ClientArg::Vscode => &["servers"],
            ClientArg::Opencode => &["mcp", "servers"],
            ClientArg::Zed => &["context_servers"],
            _ => &["mcpServers"],
        }
    }

    fn markers(self) -> &'static [&'static str] {
        match self {
            ClientArg::Claude => &[".mcp.json", ".claude", "CLAUDE.md"],
            ClientArg::Cursor => &[".cursor", ".cursorrules"],
            ClientArg::Vscode => &[".vscode"],
            ClientArg::Codex => &[".codex"],
            ClientArg::Gemini => &[".gemini", "GEMINI.md"],
            ClientArg::Opencode => &["opencode.json", "opencode.jsonc", ".opencode"],
            ClientArg::Roo => &[".roo", ".roorules"],
            ClientArg::Zed => &[".zed"],
            ClientArg::Kiro => &[".kiro"],
            ClientArg::Antigravity => &[".agents", ".agent"],
            ClientArg::Auto | ClientArg::All => &[],
        }
    }

    fn home_markers(self) -> &'static [&'static str] {
        match self {
            ClientArg::Claude => &[".claude"],
            ClientArg::Cursor => &[".cursor"],
            ClientArg::Vscode => &[".vscode"],
            ClientArg::Codex => &[".codex"],
            ClientArg::Gemini => &[".gemini/settings.json"],
            ClientArg::Opencode => &[".config/opencode"],
            ClientArg::Zed => &[".config/zed"],
            ClientArg::Kiro => &[".kiro"],
            ClientArg::Antigravity => &[
                ".gemini/config",
                ".gemini/antigravity-cli",
                ".gemini/antigravity",
            ],
            ClientArg::Roo | ClientArg::Auto | ClientArg::All => &[],
        }
    }

    fn cli_names(self) -> &'static [&'static str] {
        match self {
            ClientArg::Claude => &["claude"],
            ClientArg::Cursor => &["cursor"],
            ClientArg::Vscode => &["code"],
            ClientArg::Codex => &["codex"],
            ClientArg::Gemini => &["gemini"],
            ClientArg::Opencode => &["opencode"],
            ClientArg::Zed => &["zed"],
            ClientArg::Kiro => &["kiro"],
            ClientArg::Antigravity => &["agy"],
            ClientArg::Roo | ClientArg::Auto | ClientArg::All => &[],
        }
    }

    pub fn entry(self, command: &str, args: &[String]) -> Value {
        match self {
            ClientArg::Vscode => json!({
                "type": "stdio",
                "command": command,
                "args": args,
                "cwd": "${workspaceFolder}",
            }),
            ClientArg::Roo => json!({
                "command": command,
                "args": args,
                "cwd": "${workspaceFolder}",
            }),
            ClientArg::Opencode => {
                let mut full_cmd = Vec::with_capacity(args.len() + 1);
                full_cmd.push(command.to_string());
                full_cmd.extend(args.iter().cloned());
                json!({
                    "type": "local",
                    "command": full_cmd,
                })
            }
            _ => json!({
                "command": command,
                "args": args,
            }),
        }
    }
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

fn command_on_path(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string())
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();

    for dir in std::env::split_paths(&path_var) {
        if dir.join(name).is_file() {
            return true;
        }
        #[cfg(windows)]
        for ext in &exts {
            if dir.join(format!("{name}{ext}")).is_file() {
                return true;
            }
        }
    }
    false
}

/// Detect clients from project markers and (optionally) machine-level agent installations.
pub fn detect_clients_with(
    dir: &Path,
    home: Option<&Path>,
    has_cmd: impl Fn(&str) -> bool,
) -> Vec<ClientArg> {
    ALL_CLIENTS
        .into_iter()
        .filter(|c| {
            c.markers().iter().any(|m| dir.join(m).exists())
                || home
                    .map(|h| c.home_markers().iter().any(|m| h.join(m).exists()))
                    .unwrap_or(false)
                || c.cli_names().iter().any(|cmd| has_cmd(cmd))
        })
        .collect()
}

/// Expand client arguments into a deduplicated ordered list of concrete clients.
/// Returns `(clients, auto_fell_back)`.
pub fn resolve_clients(
    dir: &Path,
    requested: &[ClientArg],
    detect_machine: bool,
) -> (Vec<ClientArg>, bool) {
    let inputs: &[ClientArg] = if requested.is_empty() {
        &[ClientArg::Auto]
    } else {
        requested
    };
    let mut out = Vec::new();
    let mut push_unique = |c: ClientArg| {
        if !out.contains(&c) {
            out.push(c);
        }
    };
    let mut fell_back = false;
    for &c in inputs {
        match c {
            ClientArg::All => {
                for each in ALL_CLIENTS {
                    push_unique(each);
                }
            }
            ClientArg::Auto => {
                let home = if detect_machine { home_dir() } else { None };
                let detected = detect_clients_with(dir, home.as_deref(), |cmd| {
                    detect_machine && command_on_path(cmd)
                });
                if detected.is_empty() {
                    push_unique(ClientArg::Claude);
                    fell_back = true;
                } else {
                    for each in detected {
                        push_unique(each);
                    }
                }
            }
            concrete => push_unique(concrete),
        }
    }
    (out, fell_back)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Added,
    Unchanged,
    Replaced,
}

/// Insert or update the `docatlas` entry in a JSON config without touching other servers.
pub fn merge(
    mut doc: Value,
    client: ClientArg,
    entry: Value,
    force: bool,
) -> Result<(Value, Outcome), String> {
    let path = client.table_path();
    let mut cur = doc
        .as_object_mut()
        .ok_or("the config file is not a JSON object")?;
    for (i, key) in path.iter().enumerate() {
        cur = cur
            .entry((*key).to_string())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| {
                let joined = path[..=i].join(".");
                format!("`{joined}` in the config file is not an object")
            })?;
    }
    let outcome = match cur.get("docatlas") {
        None => Outcome::Added,
        Some(old) if *old == entry => Outcome::Unchanged,
        Some(_) if force => Outcome::Replaced,
        Some(_) => {
            return Err(
                "a different `docatlas` entry already exists. Use --force to replace it."
                    .to_string(),
            );
        }
    };
    cur.insert("docatlas".to_string(), entry);
    Ok((doc, outcome))
}

fn toml_string(s: &str) -> String {
    serde_json::to_string(s).expect("string serializes to JSON/TOML basic string")
}

fn render_codex_section(command: &str, args: &[String]) -> String {
    let rendered_args: Vec<String> = args.iter().map(|a| toml_string(a)).collect();
    format!(
        "[mcp_servers.docatlas]\ncommand = {}\nargs = [{}]\n",
        toml_string(command),
        rendered_args.join(", ")
    )
}

/// Strip a `# ...` TOML comment outside quoted strings.
fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

/// Parse a TOML `[table]` header into normalized dot-separated segments (returns `None` for non-headers or `[[array]]`).
fn parse_toml_header(line: &str) -> Option<Vec<String>> {
    let trimmed = strip_toml_comment(line).trim();
    if !trimmed.starts_with('[') || trimmed.starts_with("[[") || !trimmed.ends_with(']') {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for ch in inner.chars() {
        if let Some(q) = in_quote {
            if q == '"' && escaped {
                buf.push(ch);
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            } else {
                buf.push(ch);
            }
        } else {
            match ch {
                '"' | '\'' => in_quote = Some(ch),
                '.' => {
                    parts.push(buf.trim().to_string());
                    buf.clear();
                }
                _ => buf.push(ch),
            }
        }
    }
    parts.push(buf.trim().to_string());
    Some(parts)
}

fn is_toml_any_header(line: &str) -> bool {
    let trimmed = strip_toml_comment(line).trim();
    trimmed.starts_with('[') && trimmed.ends_with(']')
}

/// Insert or update `[mcp_servers.docatlas]` in a Codex `config.toml` while preserving comments and other tables.
pub fn merge_codex_toml(
    existing: &str,
    command: &str,
    args: &[String],
    force: bool,
) -> Result<(String, Outcome), String> {
    let desired_section = render_codex_section(command, args);
    let desired_body: Vec<String> = desired_section
        .lines()
        .skip(1)
        .map(|l| l.trim().to_string())
        .collect();

    let lines: Vec<&str> = existing.lines().collect();

    // Locate `[mcp_servers.docatlas]` if present.
    let mut section_start: Option<usize> = None;
    let mut current_table: Option<Vec<String>> = None;
    let mut inline_docatlas_line: Option<usize> = None;

    for (i, line) in lines.iter().enumerate() {
        if let Some(hdr) = parse_toml_header(line) {
            if hdr.len() == 2 && hdr[0] == "mcp_servers" && hdr[1] == "docatlas" {
                section_start = Some(i);
                break;
            }
            current_table = Some(hdr);
            continue;
        } else if is_toml_any_header(line) {
            current_table = None;
            continue;
        }
        if current_table.as_deref() == Some(&["mcp_servers".to_string()]) {
            let clean = strip_toml_comment(line).trim();
            if let Some((k, _)) = clean.split_once('=') {
                let key = k.trim().trim_matches('"').trim_matches('\'');
                if key == "docatlas" {
                    inline_docatlas_line = Some(i);
                }
            }
        }
    }

    if let Some(start) = section_start {
        let mut end = lines.len();
        for (i, line) in lines.iter().enumerate().skip(start + 1) {
            if is_toml_any_header(line) {
                end = i;
                break;
            }
        }
        // Keep trailing blank lines outside the section body so section spacing is preserved.
        let mut body_end = end;
        while body_end > start + 1 && lines[body_end - 1].trim().is_empty() {
            body_end -= 1;
        }

        let existing_body: Vec<String> = lines[start + 1..body_end]
            .iter()
            .map(|l| strip_toml_comment(l).trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();

        if existing_body == desired_body {
            return Ok((existing.to_string(), Outcome::Unchanged));
        }
        if !force {
            return Err(
                "a different `docatlas` entry already exists. Use --force to replace it."
                    .to_string(),
            );
        }

        let mut out_lines: Vec<String> = Vec::new();
        out_lines.extend(lines[..start].iter().map(|s| s.to_string()));
        out_lines.extend(desired_section.lines().map(|s| s.to_string()));
        out_lines.extend(lines[body_end..].iter().map(|s| s.to_string()));
        let mut out = out_lines.join("\n");
        out.push('\n');
        return Ok((out, Outcome::Replaced));
    }

    if let Some(inline_idx) = inline_docatlas_line {
        if !force {
            return Err(
                "a different `docatlas` entry already exists. Use --force to replace it."
                    .to_string(),
            );
        }
        let mut out_lines: Vec<String> = lines
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != inline_idx)
            .map(|(_, s)| s.to_string())
            .collect();
        if !out_lines.is_empty() && !out_lines.last().unwrap().trim().is_empty() {
            out_lines.push(String::new());
        }
        out_lines.extend(desired_section.lines().map(|s| s.to_string()));
        let mut out = out_lines.join("\n");
        out.push('\n');
        return Ok((out, Outcome::Replaced));
    }

    if existing.trim().is_empty() {
        return Ok((desired_section, Outcome::Added));
    }

    let mut out = existing.trim_end_matches(['\r', '\n']).to_string();
    out.push_str("\n\n");
    out.push_str(&desired_section);
    Ok((out, Outcome::Added))
}

fn clean_docs_str(docs: &str) -> String {
    let mut s = docs.replace('\\', "/");
    while s.starts_with("./") {
        s = s[2..].to_string();
    }
    while s.len() > 1 && s.ends_with('/') && !s.ends_with(":/") {
        s.pop();
    }
    if s.is_empty() {
        ".".to_string()
    } else {
        s
    }
}

fn strip_windows_verbatim(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('\\', "/");
    if let Some(rest) = raw.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else if let Some(rest) = raw.strip_prefix("//?/") {
        rest.to_string()
    } else {
        raw
    }
}

fn absolute_path_string(base: &Path, target: &str) -> Result<String, String> {
    let p = Path::new(target);
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else if base.is_absolute() {
        base.join(p)
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(base)
            .join(p)
    };
    if let Ok(canon) = std::fs::canonicalize(&joined) {
        return Ok(strip_windows_verbatim(&canon));
    }
    // Lexically normalize `.` and `..` when the directory does not exist yet (e.g. `--dry-run`).
    let mut norm = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                norm.pop();
            }
            other => norm.push(other.as_os_str()),
        }
    }
    Ok(strip_windows_verbatim(&norm))
}

fn docs_arg_for(
    client: ClientArg,
    dir: &Path,
    docs: &str,
    absolute: bool,
) -> Result<String, String> {
    let clean = clean_docs_str(docs);
    if absolute {
        return absolute_path_string(dir, &clean);
    }
    if Path::new(&clean).is_absolute() {
        return Ok(clean);
    }
    if client.uses_workspace_folder() {
        if clean == "." {
            Ok("${workspaceFolder}".to_string())
        } else {
            Ok(format!("${{workspaceFolder}}/{clean}"))
        }
    } else if client.uses_plugin_root() {
        // Plugin lives at `.agents/plugins/docatlas/`, three levels below project root.
        if clean == "." {
            Ok("${PLUGIN_ROOT}/../../..".to_string())
        } else {
            Ok(format!("${{PLUGIN_ROOT}}/../../../{clean}"))
        }
    } else {
        Ok(clean)
    }
}

const STARTER: &str = "---
title: Agent instruction index
when: you start any task in this project and need to know which instruction file applies.
tags: [index, routing, start]
---
# Agent instruction index

Add one markdown file per topic in this folder, and link each one from this index.
Start each file with frontmatter so that agents can route to it:

```markdown
---
title: Build and test
when: you build the project or run its tests.
tags: [build, test]
---
# Build and test
...
```

Check the graph with `docatlas check`. Find a topic with `docatlas search \"<task>\"`.
";

pub struct Options {
    pub dir: PathBuf,
    pub docs: String,
    pub clients: Vec<ClientArg>,
    pub detect_machine: bool,
    pub absolute: bool,
    pub force: bool,
    pub dry_run: bool,
}

pub fn run(o: &Options) -> Result<String, String> {
    let mut out = String::new();
    let say = |out: &mut String, s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    let prefix = if o.dry_run { "[dry run] would " } else { "" };

    // 1. Scaffold the docs folder when it holds no markdown yet.
    let docs_path = o.dir.join(&o.docs);
    let has_md = docs_path.is_dir()
        && std::fs::read_dir(&docs_path)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().map(|x| x == "md").unwrap_or(false));
    if has_md {
        say(
            &mut out,
            format!(
                "docs: {} already has markdown files, left unchanged",
                o.docs
            ),
        );
    } else {
        say(
            &mut out,
            format!("{prefix}create {}/README.md (starter index)", o.docs),
        );
        if !o.dry_run {
            std::fs::create_dir_all(&docs_path)
                .map_err(|e| format!("cannot create {}: {e}", docs_path.display()))?;
            std::fs::write(docs_path.join("README.md"), STARTER).map_err(|e| e.to_string())?;
        }
    }

    // 2. Register the MCP server for each target client.
    let command = if o.absolute {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        strip_windows_verbatim(&exe)
    } else {
        "docatlas".to_string()
    };

    let (clients, auto_fell_back) = resolve_clients(&o.dir, &o.clients, o.detect_machine);

    for client in clients {
        if let Some(manifest_rel) = client.plugin_manifest() {
            let manifest_path = o.dir.join(manifest_rel);
            if !manifest_path.is_file() {
                say(&mut out, format!("mcp:  {prefix}create {manifest_rel}"));
                if !o.dry_run {
                    if let Some(parent) = manifest_path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    let manifest = json!({
                        "name": "docatlas",
                        "version": env!("CARGO_PKG_VERSION"),
                        "description": "Markdown knowledge graph MCP server",
                    });
                    let text =
                        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
                    std::fs::write(&manifest_path, text)
                        .map_err(|e| format!("cannot write {}: {e}", manifest_path.display()))?;
                }
            }
        }

        let docs_arg = docs_arg_for(client, &o.dir, &o.docs, o.absolute)?;
        let args = vec!["--root".to_string(), docs_arg, "serve".to_string()];
        let path = o.dir.join(client.file());

        let (text_out, outcome) = if client.is_toml() {
            let existing = if path.is_file() {
                std::fs::read_to_string(&path).map_err(|e| e.to_string())?
            } else {
                String::new()
            };
            merge_codex_toml(&existing, &command, &args, o.force)
                .map_err(|e| format!("{}: {e}", client.file()))?
        } else {
            let doc = if path.is_file() {
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                serde_json::from_str::<Value>(&text).map_err(|e| {
                    format!(
                        "{} is not valid JSON ({e}). It may contain comments. Add the entry by hand, or fix the file.",
                        client.file()
                    )
                })?
            } else if client == ClientArg::Opencode {
                json!({"$schema": "https://opencode.ai/config.json"})
            } else {
                json!({})
            };
            let (merged, outcome) = merge(doc, client, client.entry(&command, &args), o.force)
                .map_err(|e| format!("{}: {e}", client.file()))?;
            let text = serde_json::to_string_pretty(&merged).map_err(|e| e.to_string())? + "\n";
            (text, outcome)
        };

        let what = match outcome {
            Outcome::Added => "add the docatlas server to",
            Outcome::Replaced => "replace the docatlas server in",
            Outcome::Unchanged => "leave unchanged (already registered):",
        };
        if outcome == Outcome::Unchanged {
            say(&mut out, format!("mcp:  {} {}", what, client.file()));
            continue;
        }
        say(&mut out, format!("mcp:  {prefix}{what} {}", client.file()));
        if !o.dry_run {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, text_out)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        }
    }

    say(&mut out, String::new());
    say(&mut out, "Next:".to_string());
    say(
        &mut out,
        format!("  1. Add topic files to {}/ (see its README.md).", o.docs),
    );
    say(
        &mut out,
        format!("  2. Run `docatlas --root {} check`.", o.docs),
    );
    say(
        &mut out,
        "  3. Restart your agent client so that it loads the MCP server.".to_string(),
    );
    if auto_fell_back {
        say(
            &mut out,
            "Tip: no agent directories detected; configured .mcp.json. Use --client <name> (cursor, vscode, codex, gemini, opencode, roo, zed, kiro, antigravity, all) for other agents.".to_string(),
        );
    }
    if !o.absolute {
        say(&mut out, "Note: the config runs `docatlas` from PATH. Use --absolute to store full paths for the binary and docs folder.".to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Value {
        ClientArg::Claude.entry(
            "docatlas",
            &["--root".into(), "docs/agents".into(), "serve".into()],
        )
    }

    #[test]
    fn adds_and_keeps_other_servers() {
        let doc = json!({"mcpServers": {"other": {"command": "x"}}, "extra": 1});
        let (d, o) = merge(doc, ClientArg::Claude, entry(), false).unwrap();
        assert_eq!(o, Outcome::Added);
        assert_eq!(d["mcpServers"]["other"]["command"], "x");
        assert_eq!(d["extra"], 1);
        assert_eq!(d["mcpServers"]["docatlas"]["args"][2], "serve");
    }

    #[test]
    fn idempotent_and_force() {
        let (d, _) = merge(json!({}), ClientArg::Claude, entry(), false).unwrap();
        assert_eq!(
            merge(d.clone(), ClientArg::Claude, entry(), false)
                .unwrap()
                .1,
            Outcome::Unchanged
        );
        let other = ClientArg::Claude.entry("docatlas", &["serve".into()]);
        assert!(merge(d.clone(), ClientArg::Claude, other.clone(), false).is_err());
        assert_eq!(
            merge(d, ClientArg::Claude, other, true).unwrap().1,
            Outcome::Replaced
        );
    }

    #[test]
    fn vscode_uses_servers_key_type_and_cwd() {
        let e = ClientArg::Vscode.entry(
            "docatlas",
            &[
                "--root".into(),
                "${workspaceFolder}/docs/agents".into(),
                "serve".into(),
            ],
        );
        let (d, _) = merge(json!({}), ClientArg::Vscode, e, false).unwrap();
        assert_eq!(d["servers"]["docatlas"]["type"], "stdio");
        assert_eq!(d["servers"]["docatlas"]["cwd"], "${workspaceFolder}");
        assert_eq!(
            d["servers"]["docatlas"]["args"][1],
            "${workspaceFolder}/docs/agents"
        );
    }

    #[test]
    fn opencode_uses_nested_mcp_servers_and_command_array() {
        let e = ClientArg::Opencode.entry(
            "docatlas",
            &["--root".into(), "docs/agents".into(), "serve".into()],
        );
        let (d, o) = merge(
            json!({"$schema": "https://opencode.ai/config.json"}),
            ClientArg::Opencode,
            e,
            false,
        )
        .unwrap();
        assert_eq!(o, Outcome::Added);
        assert_eq!(d["mcp"]["servers"]["docatlas"]["type"], "local");
        assert_eq!(
            d["mcp"]["servers"]["docatlas"]["command"],
            json!(["docatlas", "--root", "docs/agents", "serve"])
        );
    }

    #[test]
    fn zed_uses_context_servers_key() {
        let e = ClientArg::Zed.entry(
            "docatlas",
            &["--root".into(), "docs/agents".into(), "serve".into()],
        );
        let (d, o) = merge(json!({}), ClientArg::Zed, e, false).unwrap();
        assert_eq!(o, Outcome::Added);
        assert_eq!(d["context_servers"]["docatlas"]["command"], "docatlas");
    }

    #[test]
    fn cursor_and_roo_use_workspace_folder_for_relative_docs() {
        let tmp = std::env::temp_dir();
        assert_eq!(
            docs_arg_for(ClientArg::Cursor, &tmp, "docs/agents", false).unwrap(),
            "${workspaceFolder}/docs/agents"
        );
        assert_eq!(
            docs_arg_for(ClientArg::Cursor, &tmp, "./docs/agents/", false).unwrap(),
            "${workspaceFolder}/docs/agents"
        );
        assert_eq!(
            docs_arg_for(ClientArg::Cursor, &tmp, ".", false).unwrap(),
            "${workspaceFolder}"
        );
        assert_eq!(
            docs_arg_for(ClientArg::Roo, &tmp, "docs/agents", false).unwrap(),
            "${workspaceFolder}/docs/agents"
        );
        assert_eq!(
            docs_arg_for(ClientArg::Claude, &tmp, "docs/agents", false).unwrap(),
            "docs/agents"
        );
        assert_eq!(
            docs_arg_for(ClientArg::Antigravity, &tmp, "docs/agents", false).unwrap(),
            "${PLUGIN_ROOT}/../../../docs/agents"
        );
        assert_eq!(
            docs_arg_for(ClientArg::Antigravity, &tmp, ".", false).unwrap(),
            "${PLUGIN_ROOT}/../../.."
        );
    }

    #[test]
    fn codex_toml_merge_preserves_comments_and_other_tables() {
        let args = vec!["--root".into(), "docs/agents".into(), "serve".into()];
        let initial = "# project settings\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"npx\"\nargs = [\"-y\", \"other\"]\n";
        let (added, outcome) = merge_codex_toml(initial, "docatlas", &args, false).unwrap();
        assert_eq!(outcome, Outcome::Added);
        assert!(added.contains("# project settings"));
        assert!(added.contains("[mcp_servers.other]"));
        assert!(added.contains("[mcp_servers.docatlas]\ncommand = \"docatlas\"\nargs = [\"--root\", \"docs/agents\", \"serve\"]\n"));

        // Idempotent re-run
        let (_, outcome2) = merge_codex_toml(&added, "docatlas", &args, false).unwrap();
        assert_eq!(outcome2, Outcome::Unchanged);

        // Conflict without --force
        let new_args = vec!["--root".into(), "knowledge".into(), "serve".into()];
        assert!(merge_codex_toml(&added, "docatlas", &new_args, false).is_err());

        // Replace with --force
        let (replaced, outcome3) = merge_codex_toml(&added, "docatlas", &new_args, true).unwrap();
        assert_eq!(outcome3, Outcome::Replaced);
        assert!(replaced.contains("[mcp_servers.other]"));
        assert!(replaced.contains("args = [\"--root\", \"knowledge\", \"serve\"]"));
        assert!(!replaced.contains("docs/agents"));
    }

    #[test]
    fn rejects_non_object() {
        assert!(merge(json!([]), ClientArg::Claude, entry(), false).is_err());
        assert!(merge(json!({"mcpServers": 3}), ClientArg::Claude, entry(), false).is_err());
        assert!(merge(
            json!({"mcp": {"servers": "bad"}}),
            ClientArg::Opencode,
            ClientArg::Opencode.entry("docatlas", &["serve".into()]),
            false
        )
        .is_err());
    }

    #[test]
    fn auto_detects_project_and_machine_agents() {
        let dir = std::env::temp_dir().join(format!("docatlas-detect-test-{}", std::process::id()));
        let fake_home =
            std::env::temp_dir().join(format!("docatlas-home-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fake_home);
        std::fs::create_dir_all(dir.join(".cursor")).unwrap();
        std::fs::create_dir_all(dir.join(".codex")).unwrap();
        std::fs::create_dir_all(fake_home.join(".gemini/config")).unwrap();

        // Project-only detection
        let (clients, fell_back) = resolve_clients(&dir, &[ClientArg::Auto], false);
        assert!(!fell_back);
        assert_eq!(clients, vec![ClientArg::Cursor, ClientArg::Codex]);

        // Combined project + machine detection (home dir + PATH binary)
        let combined = detect_clients_with(&dir, Some(&fake_home), |cmd| cmd == "zed");
        assert_eq!(
            combined,
            vec![
                ClientArg::Cursor,
                ClientArg::Codex,
                ClientArg::Zed,
                ClientArg::Antigravity,
            ]
        );

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fake_home);
    }

    #[test]
    fn run_writes_all_files_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("docatlas-init-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let o = Options {
            dir: dir.clone(),
            docs: "docs/agents".into(),
            clients: vec![ClientArg::All],
            detect_machine: false,
            absolute: false,
            force: false,
            dry_run: false,
        };
        run(&o).unwrap();
        assert!(dir.join("docs/agents/README.md").is_file());
        for c in ALL_CLIENTS {
            assert!(dir.join(c.file()).is_file(), "{}", c.file());
        }
        assert!(dir.join(".agents/plugins/docatlas/plugin.json").is_file());
        let agy_cfg: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join(".agents/plugins/docatlas/mcp_config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            agy_cfg["mcpServers"]["docatlas"]["args"][1],
            "${PLUGIN_ROOT}/../../../docs/agents"
        );

        // Verify Cursor got ${workspaceFolder}/docs/agents
        let cursor: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".cursor/mcp.json")).unwrap())
                .unwrap();
        assert_eq!(
            cursor["mcpServers"]["docatlas"]["args"][1],
            "${workspaceFolder}/docs/agents"
        );

        // Verify VS Code got servers + type + cwd + ${workspaceFolder}/docs/agents
        let vscode: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".vscode/mcp.json")).unwrap())
                .unwrap();
        assert_eq!(vscode["servers"]["docatlas"]["type"], "stdio");
        assert_eq!(vscode["servers"]["docatlas"]["cwd"], "${workspaceFolder}");
        assert_eq!(
            vscode["servers"]["docatlas"]["args"][1],
            "${workspaceFolder}/docs/agents"
        );

        // Verify Codex got valid TOML
        let codex = std::fs::read_to_string(dir.join(".codex/config.toml")).unwrap();
        assert!(codex.contains("[mcp_servers.docatlas]"));

        // Verify OpenCode got $schema + mcp.servers.docatlas
        let opencode: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("opencode.json")).unwrap())
                .unwrap();
        assert_eq!(opencode["$schema"], "https://opencode.ai/config.json");
        assert_eq!(opencode["mcp"]["servers"]["docatlas"]["type"], "local");

        // Verify idempotency
        let again = run(&o).unwrap();
        assert!(again.contains("already registered"));
        assert!(!again.contains("add the docatlas server"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn absolute_flag_writes_absolute_docs_and_binary() {
        let dir = std::env::temp_dir().join(format!("docatlas-abs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let o = Options {
            dir: dir.clone(),
            docs: "docs/agents".into(),
            clients: vec![ClientArg::Cursor, ClientArg::Codex],
            detect_machine: false,
            absolute: true,
            force: false,
            dry_run: false,
        };
        run(&o).unwrap();
        let cursor: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".cursor/mcp.json")).unwrap())
                .unwrap();
        let root_arg = cursor["mcpServers"]["docatlas"]["args"][1]
            .as_str()
            .unwrap();
        assert!(Path::new(root_arg).is_absolute(), "got {root_arg}");
        assert!(
            !root_arg.starts_with("//?/"),
            "got verbatim path {root_arg}"
        );
        let cmd = cursor["mcpServers"]["docatlas"]["command"]
            .as_str()
            .unwrap();
        assert!(Path::new(cmd).is_absolute(), "got {cmd}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
