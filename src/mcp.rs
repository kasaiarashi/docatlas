//! Minimal MCP server over stdio (newline-delimited JSON-RPC 2.0).
//! The graph reloads on each tool call, so edited files show up without a restart.

use crate::render;
use crate::view::View;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const INSTRUCTIONS: &str = "docatlas serves the project's markdown knowledge graph. \
Start with graph_map (cheapest overview) or graph_search (ranked matches for a task), \
then call graph_get with an id for an outline or id#slug for a specific section.";

fn tools() -> Value {
    json!([
        {
            "name": "graph_map",
            "description": "List every node: id | title | when to read it. Cheapest overview.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "graph_search",
            "description": "Find the nodes and sections relevant to a task. Returns ids and section slugs, not content.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Task description or keywords to match against nodes and sections."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of matching nodes to return (default 5)."
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        },
        {
            "name": "graph_get",
            "description": "Read a node outline (id), one section (id#slug), or the whole body (full=true). Prefer sections.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Node id (for outline or full body) or id#slug (for one section)."
                    },
                    "full": {
                        "type": "boolean",
                        "description": "When true and target has no #slug, return the full markdown body."
                    }
                },
                "required": ["target"],
                "additionalProperties": false
            }
        },
        {
            "name": "graph_links",
            "description": "Show what a node links to and what links to it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "Node id to inspect."
                    }
                },
                "required": ["id"],
                "additionalProperties": false
            }
        }
    ])
}

fn call(view: &View, name: &str, a: &Value) -> Result<String, String> {
    let g = view.load()?;
    let s = |k: &str| {
        a.get(k)
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("missing argument: {k}"))
    };
    match name {
        "graph_map" => Ok(render::map(&g)),
        "graph_search" => {
            let n = a
                .get("limit")
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
                })
                .unwrap_or(5) as usize;
            Ok(render::search_text(&g, s("query")?, n))
        }
        "graph_get" => render::get(
            &g,
            s("target")?,
            a.get("full").and_then(|v| v.as_bool()).unwrap_or(false),
        ),
        "graph_links" => render::links(&g, s("id")?),
        _ => Err(format!("unknown tool: {name}")),
    }
}

/// Handle one JSON-RPC line. Returns `None` for empty lines, invalid JSON, or notifications.
pub fn handle_message(view: &View, line: &str) -> Option<Value> {
    let trimmed = line.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    let req = serde_json::from_str::<Value>(trimmed).ok()?;
    let method = req.get("method").and_then(|m| m.as_str())?;
    // JSON-RPC notifications omit `id` (or some clients serialize `id: null`). Never reply.
    let id = req.get("id").filter(|v| !v.is_null()).cloned()?;
    if method.starts_with("notifications/") {
        return None;
    }

    let result = match method {
        "initialize" => {
            let version = req
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "docatlas", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "resources/list" => json!({"resources": []}),
        "resources/templates/list" => json!({"resourceTemplates": []}),
        "prompts/list" => json!({"prompts": []}),
        "logging/setLevel" => json!({}),
        "tools/call" => {
            let p = req.get("params").unwrap_or(&Value::Null);
            let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = p.get("arguments").unwrap_or(&Value::Null);
            match call(view, name, args) {
                Ok(t) => json!({"content": [{"type": "text", "text": t}], "isError": false}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            }
        }
        _ => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32601, "message": format!("method not found: {method}")}
            }));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

pub fn serve(view: &View) {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if let Some(resp) = handle_message(view, &line) {
            let _ = writeln!(out, "{resp}");
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(root: &std::path::Path) -> View {
        View {
            root: Some(root.to_path_buf()),
            no_api: false,
        }
    }

    fn temp_docs(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("docatlas-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("README.md"),
            "---\ntitle: Index\nwhen: starting a task\ntags: [index]\n---\n# Index\nSee [build](build.md).\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("build.md"),
            "---\ntitle: Build\nwhen: compiling or testing\ntags: [build, test]\n---\n# Build\n## Tests\nRun cargo test.\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn initialize_and_notifications() {
        let dir = temp_docs("init");
        let resp = handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        )
        .unwrap();
        assert_eq!(resp["id"], 1);
        assert_eq!(resp["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(resp["result"]["serverInfo"]["name"], "docatlas");
        assert!(resp["result"]["instructions"].is_string());

        // Notifications without id or with id: null must produce no reply.
        assert!(handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());
        assert!(handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":null,"method":"notifications/initialized"}"#
        )
        .is_none());
        assert!(handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":9,"method":"notifications/cancelled"}"#
        )
        .is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tools_list_and_startup_probes() {
        let dir = temp_docs("probes");
        let list = handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":"t1","method":"tools/list"}"#,
        )
        .unwrap();
        assert_eq!(list["id"], "t1");
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4);
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object");
            assert_eq!(t["inputSchema"]["additionalProperties"], false);
        }

        // Clients that probe resources/prompts on startup get empty lists, not -32601.
        let res = handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#,
        )
        .unwrap();
        assert_eq!(res["result"]["resources"], json!([]));
        let prompts = handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":3,"method":"prompts/list"}"#,
        )
        .unwrap();
        assert_eq!(prompts["result"]["prompts"], json!([]));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tools_call_handles_omitted_args_and_float_limit() {
        let dir = temp_docs("call");
        // graph_map without arguments field
        let map = handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"graph_map"}}"#,
        )
        .unwrap();
        assert_eq!(map["result"]["isError"], false);
        let text = map["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("README"));
        assert!(text.contains("build"));

        // graph_search with float limit (5.0)
        let search = handle_message(
            &view(&dir),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"graph_search","arguments":{"query":"compiling","limit":2.0}}}"#,
        )
        .unwrap();
        assert_eq!(search["result"]["isError"], false);
        assert!(search["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("build"));

        // UTF-8 BOM prefix on request line
        let bom_ping = handle_message(
            &view(&dir),
            "\u{feff}{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}",
        )
        .unwrap();
        assert_eq!(bom_ping["result"], json!({}));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn api_pages_are_nodes_and_can_be_hidden() {
        let dir = temp_docs("api");
        std::fs::create_dir_all(dir.join("api")).unwrap();
        std::fs::write(
            dir.join("api/A.Client.md"),
            "---\nsymbol: A::Client\nkind: class\n---\n# A::Client\nOpens a socket.\n",
        )
        .unwrap();
        let call = |v: &View, name: &str, args: Value| {
            let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
            let resp = handle_message(v, &req.to_string()).unwrap();
            resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let mut v = view(&dir);
        assert!(call(&v, "graph_map", json!({})).contains("api/A.Client | A::Client"));
        let hit = call(&v, "graph_search", json!({"query": "A::Client"}));
        assert!(hit.starts_with("1. api/A.Client"), "{hit}");
        v.no_api = true;
        assert!(!call(&v, "graph_map", json!({})).contains("A.Client"));
        assert!(call(&v, "graph_search", json!({"query": "socket"})).starts_with("No match"));
        // An exact id still works.
        assert!(call(&v, "graph_get", json!({"target": "api/A.Client"})).contains("A::Client"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_relative_root_reports_cwd() {
        let resp = handle_message(
            &view(std::path::Path::new("definitely-missing-docatlas-dir-xyz")),
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"graph_map"}}"#,
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(msg.contains("cwd:"), "got {msg}");
    }
}
