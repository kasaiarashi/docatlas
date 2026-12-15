//! `docatlas init`: scaffold a docs folder and register the MCP server in a client config.

use clap::ValueEnum;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub enum ClientArg {
    /// `.mcp.json` (Claude Code).
    Claude,
    /// `.cursor/mcp.json`.
    Cursor,
    /// `.vscode/mcp.json`.
    Vscode,
    /// All of the above.
    All,
}

impl ClientArg {
    fn expand(self) -> Vec<ClientArg> {
        match self {
            ClientArg::All => vec![ClientArg::Claude, ClientArg::Cursor, ClientArg::Vscode],
            c => vec![c],
        }
    }
    fn file(self) -> &'static str {
        match self {
            ClientArg::Claude | ClientArg::All => ".mcp.json",
            ClientArg::Cursor => ".cursor/mcp.json",
            ClientArg::Vscode => ".vscode/mcp.json",
        }
    }
    /// Top-level key that holds the server table.
    fn key(self) -> &'static str {
        match self {
            ClientArg::Vscode => "servers",
            _ => "mcpServers",
        }
    }
    fn entry(self, command: &str, args: &[String]) -> Value {
        match self {
            ClientArg::Vscode => json!({"type": "stdio", "command": command, "args": args}),
            _ => json!({"command": command, "args": args}),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Added,
    Unchanged,
    Replaced,
}

/// Insert or update the `docatlas` entry without touching other servers.
pub fn merge(
    mut doc: Value,
    client: ClientArg,
    entry: Value,
    force: bool,
) -> Result<(Value, Outcome), String> {
    let obj = doc
        .as_object_mut()
        .ok_or("the config file is not a JSON object")?;
    let servers = obj
        .entry(client.key().to_string())
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| format!("`{}` in the config file is not an object", client.key()))?;
    let outcome = match servers.get("docatlas") {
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
    servers.insert("docatlas".to_string(), entry);
    Ok((doc, outcome))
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
    pub client: ClientArg,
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

    // 2. Register the MCP server.
    let command = if o.absolute {
        std::env::current_exe()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/")
    } else {
        "docatlas".to_string()
    };
    let args = vec![
        "--root".to_string(),
        o.docs.replace('\\', "/"),
        "serve".to_string(),
    ];
    for client in o.client.expand() {
        let path = o.dir.join(client.file());
        let doc = if path.is_file() {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            serde_json::from_str::<Value>(&text).map_err(|e| {
                format!("{} is not valid JSON ({e}). It may contain comments. Add the entry by hand, or fix the file.", client.file())
            })?
        } else {
            json!({})
        };
        let (merged, outcome) = merge(doc, client, client.entry(&command, &args), o.force)
            .map_err(|e| format!("{}: {e}", client.file()))?;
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
            let text = serde_json::to_string_pretty(&merged).map_err(|e| e.to_string())? + "\n";
            std::fs::write(&path, text)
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
    if !o.absolute {
        say(&mut out, "Note: the config runs `docatlas` from PATH. Use --absolute to store the full path of this binary.".to_string());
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
    fn vscode_uses_servers_key_and_type() {
        let e = ClientArg::Vscode.entry("docatlas", &["serve".into()]);
        let (d, _) = merge(json!({}), ClientArg::Vscode, e, false).unwrap();
        assert_eq!(d["servers"]["docatlas"]["type"], "stdio");
    }

    #[test]
    fn rejects_non_object() {
        assert!(merge(json!([]), ClientArg::Claude, entry(), false).is_err());
        assert!(merge(json!({"mcpServers": 3}), ClientArg::Claude, entry(), false).is_err());
    }

    #[test]
    fn run_writes_files_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("docatlas-init-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let o = Options {
            dir: dir.clone(),
            docs: "docs/agents".into(),
            client: ClientArg::All,
            absolute: false,
            force: false,
            dry_run: false,
        };
        run(&o).unwrap();
        assert!(dir.join("docs/agents/README.md").is_file());
        for f in [".mcp.json", ".cursor/mcp.json", ".vscode/mcp.json"] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        let again = run(&o).unwrap();
        assert!(again.contains("already registered"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
