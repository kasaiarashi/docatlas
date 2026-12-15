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
```

`--root` defaults to `.` and reads `DOCATLAS_ROOT`.

## Install

- Prebuilt binary (Windows, macOS, Linux): download from the [releases page](https://github.com/kasaiarashi/docatlas/releases), unpack, and put `docatlas` on your PATH.
- With [cargo-binstall](https://github.com/cargo-bins/cargo-binstall): `cargo binstall docatlas --git https://github.com/kasaiarashi/docatlas`
- From source (recent stable Rust): `cargo install --git https://github.com/kasaiarashi/docatlas docatlas`

The binary is named `docatlas`. Check it with `docatlas --version`.

## Use in a project

1. Install `docatlas` (above).
2. Put linked markdown files in a folder, for example `docs/agents/`.
3. Keep the root `AGENTS.md` short: the always-on rules and one line that says how to run `docatlas search`.
4. Register the MCP server (tools: `graph_map`, `graph_search`, `graph_get`, `graph_links`). Example `.mcp.json`:

```json
{ "mcpServers": { "docatlas": { "command": "docatlas", "args": ["--root", "docs/agents", "serve"] } } }
```

The server reloads the files on every call, so edits apply without a restart. Run `docatlas check` in CI or before a submit.

## Design

Ranking uses idf-weighted token matches: title 5, tags 4, `when` 4, headings 3, body log-scaled. No index file, no network, no embeddings.
Source: `src/graph.rs` (model, parsing, links), `src/search.rs` (ranking), `src/render.rs` (text output), `src/mcp.rs` (stdio server).

## License

MIT. See [LICENSE](LICENSE).
