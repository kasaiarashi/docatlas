# docatlas (`docatlas`)

[![CI](https://github.com/kasaiarashi/docatlas/actions/workflows/ci.yml/badge.svg)](https://github.com/kasaiarashi/docatlas/actions/workflows/ci.yml) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A markdown knowledge graph that AI agents query on demand. It replaces one huge instruction file (`AGENTS.md`, `CLAUDE.md`)
with small linked files. The agent loads a short index, then fetches only the section a task needs.

- **Node**: a markdown file. Optional frontmatter: `title`, `when` (the trigger to read it), `tags: [a, b]`, `links: [id]`, `id`.
  Without frontmatter, the title is the first `# heading`, and a `**Read this when:** ...` line sets `when`.
- **Edge**: a markdown link to a `.md` file, a `[[wikilink]]`, or `links:` in frontmatter. Backlinks are computed.
- **Section**: each heading is addressable as `<id>#<slug>`.
- A link to an existing file outside the graph folder is external, not dangling.

## Commands

```text
docatlas [--root DIR] map                  one line per node: id | title | when
docatlas [--root DIR] search <task text>   ranked nodes and best sections (ids only, no content)
docatlas [--root DIR] get <id>             outline, links, backlinks
docatlas [--root DIR] get <id>#<slug>      one section
docatlas [--root DIR] get <id> --full      whole body
docatlas [--root DIR] links <id>
docatlas [--root DIR] check                exit 1 on a dangling link; warns on a missing `when`
docatlas [--root DIR] serve                MCP server on stdio
docatlas init [--client C] [--dry-run]     scaffold docs/agents and register the MCP server
docatlas update [--check] [--version V]    update this binary from GitHub releases
```

`--root` defaults to `.` and reads `DOCATLAS_ROOT`.

## Install

macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/kasaiarashi/docatlas/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/kasaiarashi/docatlas/main/install.ps1 | iex
```

The scripts download the release for your platform, verify its SHA-256 checksum, and install `docatlas` to `~/.local/bin` (Windows: `%LOCALAPPDATA%\docatlas\bin`, added to the user PATH).
Options are environment variables: `DOCATLAS_VERSION`, `DOCATLAS_INSTALL_DIR`, and on Windows `DOCATLAS_NO_PATH=1`.

Other ways:

- Download an archive from the [releases page](https://github.com/kasaiarashi/docatlas/releases).
- `cargo install docatlas` (from crates.io).
- `cargo binstall docatlas` (prebuilt binary through [cargo-binstall](https://github.com/cargo-bins/cargo-binstall)).

Check the install with `docatlas --version`.

## Update

```text
docatlas update            install the latest release (checksum verified)
docatlas update --check    report whether a newer release exists
docatlas update --version 1.0.0   install a specific version
```

If you installed with `cargo install`, update with `cargo install docatlas --force` instead.

## Use in a project

1. Install `docatlas` (above).
2. In the project folder, run `docatlas init`. It does two things:
   - creates `docs/agents/README.md` (a starter index) when the folder has no markdown yet,
   - auto-detects installed and project-configured AI agents and registers the MCP server for each one (falling back to `.mcp.json`), keeping your other servers.
3. Add one markdown file per topic and link each from the index. Run `docatlas --root docs/agents check`.
4. Restart your agent client so that it loads the server.

```text
docatlas init                         auto-detect installed & project agents (falls back to .mcp.json)
docatlas init --client claude         .mcp.json (Claude Code, GitHub Copilot CLI)
docatlas init --client cursor         .cursor/mcp.json (uses ${workspaceFolder})
docatlas init --client vscode         .vscode/mcp.json (servers key, type: stdio, cwd)
docatlas init --client codex          .codex/config.toml ([mcp_servers.docatlas])
docatlas init --client gemini         .gemini/settings.json
docatlas init --client opencode       opencode.json (mcp.servers, type: local)
docatlas init --client roo            .roo/mcp.json (uses ${workspaceFolder} and cwd)
docatlas init --client zed            .zed/settings.json (context_servers key)
docatlas init --client kiro           .kiro/settings/mcp.json
docatlas init --client antigravity    .agents/plugins/docatlas/{plugin.json,mcp_config.json}
docatlas init --client cursor,codex   multiple clients (comma-separated or repeatable)
docatlas init --client all            all supported project-level clients
docatlas --root knowledge init        use the folder `knowledge` instead of `docs/agents`
docatlas init --dry-run               show the changes, write nothing
docatlas init --absolute              store full paths for this binary and the docs folder
docatlas init --force                 replace a different existing `docatlas` entry
```

`init` is safe to run again. It never overwrites a different `docatlas` entry without `--force`. If a config file has comments
(for example `.vscode/mcp.json`) it stops and asks you to add the entry by hand, so that no comment is lost.

Manual setup (any MCP client). The tools are `graph_map`, `graph_search`, `graph_get`, `graph_links`:

```json
{ "mcpServers": { "docatlas": { "command": "docatlas", "args": ["--root", "docs/agents", "serve"] } } }
```

The server reloads the files on every call, so edits apply without a restart. Run `docatlas check` in CI or before a submit.

## Design

Ranking uses idf-weighted token matches: title 5, tags 4, `when` 4, headings 3, body log-scaled. No index file, no network, no embeddings.
Source: `src/graph.rs` (model, parsing, links), `src/search.rs` (ranking), `src/render.rs` (text output), `src/mcp.rs` (stdio server).

## License

MIT. See [LICENSE](LICENSE).
