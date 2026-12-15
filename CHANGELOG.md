# Changelog

## 1.0.0

First release.

- Markdown files as nodes. Links, wikilinks and frontmatter `links` as edges. Headings as addressable sections.
- CLI `docatlas`: `map`, `search`, `get`, `links`, `check`, `serve`, `update`, `init`.
- MCP server on stdio with the tools `graph_map`, `graph_search`, `graph_get`, `graph_links`.
- `docatlas update`: replaces the binary with the latest GitHub release after a SHA-256 check (`--check`, `--version`).
- `docatlas init`: scaffolds a docs folder and registers the MCP server in `.mcp.json`, `.cursor/mcp.json` or `.vscode/mcp.json`. It keeps other servers and is safe to re-run.
- Installers: `install.sh` (macOS, Linux) and `install.ps1` (Windows).
- Prebuilt binaries for Windows x64, macOS (Apple Silicon and Intel) and Linux x64 (static).
