# Changelog

## 0.2.0

- New command `docatlas update`: replaces the binary with the latest GitHub release after a SHA-256 check. Options: `--check`, `--version`.
- New installers: `install.sh` (macOS, Linux) and `install.ps1` (Windows).
- Fix: the Windows release checksum file used CRLF line endings.

## 0.1.0

First release.

- Markdown files as nodes. Links, wikilinks and frontmatter `links` as edges. Headings as addressable sections.
- CLI `docatlas`: `map`, `search`, `get`, `links`, `check`, `serve`.
- MCP server on stdio with the tools `graph_map`, `graph_search`, `graph_get`, `graph_links`.
