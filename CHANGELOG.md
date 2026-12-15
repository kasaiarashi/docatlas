# Changelog

## 1.0.0

First release.

- Markdown files as nodes. Links, wikilinks and frontmatter `links` as edges. Headings as addressable sections.
- CLI `docatlas`: `map`, `search`, `get`, `links`, `check`, `serve`, `update`.
- MCP server on stdio with the tools `graph_map`, `graph_search`, `graph_get`, `graph_links`.
- `docatlas update`: replaces the binary with the latest GitHub release after a SHA-256 check (`--check`, `--version`).
- Installers: `install.sh` (macOS, Linux) and `install.ps1` (Windows).
- Prebuilt binaries for Windows x64, macOS (Apple Silicon and Intel) and Linux x64 (static).
