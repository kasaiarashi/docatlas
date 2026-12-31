# Changelog

## 1.1.1

- `docatlas init`: fix Antigravity workspace MCP registration by generating a workspace plugin at `.agents/plugins/docatlas/{plugin.json,mcp_config.json}` using `${PLUGIN_ROOT}` (validated with `agy plugin validate --strict`).
- `docatlas init`: auto-detect installed AI agents on the machine (home config directories and CLIs on `PATH`) in addition to project-level markers.
- `docatlas`: strip leading UTF-8 BOM when parsing markdown files so frontmatter on Windows-saved files parses cleanly.

## 1.1.0

- `docatlas init`: fix MCP config generation for non-Claude agents:
  - Use `${workspaceFolder}` (and `cwd` where supported) for Cursor (`.cursor/mcp.json`), VS Code (`.vscode/mcp.json`), and Roo Code (`.roo/mcp.json`) so relative `--root` paths resolve regardless of launch working directory.
  - Add support for Codex (`.codex/config.toml`), Gemini CLI (`.gemini/settings.json`), OpenCode (`opencode.json`), Roo Code (`.roo/mcp.json`), Zed (`.zed/settings.json`), Kiro (`.kiro/settings/mcp.json`), and Antigravity (`.agents/mcp_config.json`).
  - Default `docatlas init` to auto-detect existing agent configs in the project (falling back to `.mcp.json`), and accept comma-separated or repeatable `--client` flags.
  - Make `--absolute` write absolute paths for both the binary and the docs folder (without Windows verbatim `\\?\` prefixes).
- `docatlas serve`: improve MCP stdio compatibility across clients:
  - Ignore notifications with `"id": null` or `notifications/*` methods.
  - Answer startup probes (`resources/list`, `resources/templates/list`, `prompts/list`, `logging/setLevel`) with empty valid results.
  - Include `instructions` in `initialize`, parameter descriptions and `additionalProperties: false` in `tools/list`, float `limit` / omitted `arguments` handling, UTF-8 BOM stripping, and `cwd` context on missing relative root errors.

## 1.0.0

First release.

- Markdown files as nodes. Links, wikilinks and frontmatter `links` as edges. Headings as addressable sections.
- CLI `docatlas`: `map`, `search`, `get`, `links`, `check`, `serve`, `update`, `init`.
- MCP server on stdio with the tools `graph_map`, `graph_search`, `graph_get`, `graph_links`.
- `docatlas update`: replaces the binary with the latest GitHub release after a SHA-256 check (`--check`, `--version`).
- `docatlas init`: scaffolds a docs folder and registers the MCP server in `.mcp.json`, `.cursor/mcp.json` or `.vscode/mcp.json`. It keeps other servers and is safe to re-run.
- Installers: `install.sh` (macOS, Linux) and `install.ps1` (Windows).
- Prebuilt binaries for Windows x64, macOS (Apple Silicon and Intel) and Linux x64 (static).
