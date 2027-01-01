# Changelog

## 1.3.0

For build systems and large projects.

### Added

- `[site] sidebar = "lazy"`: the sidebar is written once and drawn by a script, so that the pages of a large site stay small. In a trial with 12,000 API pages the site went from 320 MB to 77 MB.
- `docatlas index` names each C++ declaration that it cannot read (file, line, text, and the macro that may be the cause), and writes them into the index as `diagnostics`. `--strict` (also on `generate`) exits with 1.
- `docatlas pages --prune`: removes the pages whose symbol is gone. A page with human text stays, gets `orphan: true`, and is left out of the sites.
- `docatlas generate --check` writes nothing and exits with 1 when a page would change.
- `docatlas generate --version V` and `--out-root DIR`; `docatlas build --out-root DIR`.
- `docatlas build --archive FILE.zip`: the site as one file.
- `docatlas serve-site --dir DIR [--port N] [--parent-pid PID]`: a read-only web server for this computer only.
- `docatlas check --audience L`: fails on a link from a page of level L or below to a page above it.
- `docatlas update --version V --dir DIR [--sha256 HASH]`: one pinned binary in a folder of your choice.
- `docatlas build` prints the size of the site, of the search data and of the biggest page.
- `[audience] strict_ignore`: names that the check of left out names does not look for.

### Fixed

- `--strict-audience` no longer reports a one-word name such as `main` inside a file name, a path or a compound (`main.cpp`, `origin/main`, `main-loop`).

## 1.2.0

docatlas becomes a documentation platform: it reads symbols from source code, writes API pages that keep your notes, and builds a static site. The agent commands keep their names, output and node ids.

### Added: platform

- `docatlas.toml`: one file for the graph, sources, audiences, pages, site and versions ([config.md](docs/design/config.md)). Every command finds it from any folder below it, or takes `--config FILE`. An unknown key is an error.
- `docatlas generate`: runs `index`, `pages` and `build`. A second run changes no file.
- C++, C#, Lua and plugin languages work in one project: one graph, one site, one search. The grammars are behind the Cargo features `lang-cpp`, `lang-csharp` and `lang-lua`, all on by default.
- Documents in `docs/design/` for the symbol index, the pages, the site, the configuration and the plugin protocol.

### Added: symbol index

- `docatlas index`: writes a sorted JSON symbol index of each `[[source]]` (`--out FILE`, `--out -` for stdout), or of one folder with `--lang L --root DIR`. Equal sources give equal bytes.
- C++ headers: namespaces, classes, templates, overloads, enums, aliases, constants, macros, `#include` targets. `[cpp]` names the export, attribute and deprecation macros of the project, also when they stand on the line above a declaration.
- C#: types, records, generics, properties, indexers, events, delegates, operators, `partial` types, `#if` branches, `[Obsolete]` and XML comments. `[csharp]` sets the access levels and namespaces.
- Lua: globals, returned module tables, methods, `---@class` and `---@field`, plain, LuaLS and LDoc comments, and `require` across files. `[lua]` sets the access levels and the folders of `require`.
- Plugins: a `[[plugin]]` program in any language reads a file list as JSON from stdin and prints symbols as JSON ([plugin-protocol.md](docs/design/plugin-protocol.md)). It runs without a shell and with a time limit. A plugin for a built-in language replaces the built-in extractor. `docatlas index --plugin L` runs one plugin to test it.

### Added: API pages

- `docatlas pages`: writes one markdown page for each class, function group and other top-level symbol (`--index`, `--out`, `--audience`). Text between the `BEGIN HUMAN` and `END HUMAN` marks survives each run.
- A changed declaration sets `needs-review: true`, and only a person sets it back. Notes follow a changed signature. Notes of a removed symbol move to "Orphaned Symbols". A page without a symbol stays and is named.
- Files with `\r\n` keep it.
- `docatlas coverage`: symbols with a source comment, with a note, and with none (`--by-module`, `--list-missing`, `--module`, `--audience`, `--index`, `--pages`). `--fail-on-undocumented` exits with 1.

### Added: site

- `docatlas build`: a static site that works from the disk, without a server or a network. It has a top bar, a sidebar, breadcrumbs, a table of contents, callouts, code colours, light and dark themes, a print style, and a layout for narrow screens. The address of a page is its node id plus `.html`.
- API pages with signature, members, links between types, source file, review and audience badges, and overviews by module.
- Full-text search in the browser (`/` or Ctrl+K) with filters by navigation group. It needs no server.
- `[site]` and `[[site.nav]]`: title, logo, favicon, colours, extra CSS, start page, left out pages, sidebar groups, `base_url` for `sitemap.xml` and canonical links. `--templates` or `[site] templates` replaces the built-in templates.
- Audiences: `[audience]` orders the levels and maps your macros to them. Each `[[output]]` is one site, and `--audience L` builds one level. Pages and members above the level are left out of pages, navigation, links, search and map. A public text that names one gives a warning, and `--strict-audience` makes it an error.
- Versions: `docatlas build --version V` writes `<out>/V/` and refreshes the version list and the redirect at `<out>/`. Pages have a version switcher, and old versions show a bar with a link to the latest. A name with a suffix, such as `2.0.0-rc1` or `2.0.0rc1`, is a preview.
- Dependency map (`_docatlas/map.html`): links between documents, includes and imports between files, documents and the symbols they mention, and a heat map of the documentation coverage. It works with mouse and keyboard.
- Each page lists the documents that link to it.
- Images and files that a page links are copied into the site. A missing file gives a warning, and a linked file never replaces a page of the site.

### Added: agent commands

- `map`, `search`, `get`, `links`, `check` and the MCP tools find API pages like guides, with the same ids as the site.
- `--no-api` or `[graph] api = false` keeps API pages out of `map`, `search` and the MCP tools. `get` with an exact id still works.
- `[[Net::Client]]` links to the page of that symbol when no node has this id.

### Changed: agent commands

- Without `--root` and `DOCATLAS_ROOT`, the folder is `[graph] root` of the nearest `docatlas.toml`. Without that file it is the current folder, as before.
- `search`: an API page keeps a quarter of its score unless the query names its symbol (`Client`, `Net::Client`, `door.open`, `npc:say`), so that a guide stands before thousands of class pages. A graph without API pages keeps its order and scores.
- `check` does not warn about a missing `when` or a missing inbound link on an API page.
- Links in inline code (`` `[[x]]` ``, `` `[a](b.md)` ``) are no links any more. `links`, `get` and `check` no longer list them, so `check` reports fewer dangling links.
- A code fence ends only with a fence of the same character that is at least as long, as in CommonMark. Before, any fence line ended it. In a page with nested fences, the outline of `get` and the sections of `search` no longer have headings that stand inside code, and the ones behind it are no longer missing.
- A `--root` that does not exist: the commands now name the current folder in the error too, as the MCP server did.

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
