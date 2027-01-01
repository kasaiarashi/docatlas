# docatlas (`docatlas`)

[![CI](https://github.com/kasaiarashi/docatlas/actions/workflows/ci.yml/badge.svg)](https://github.com/kasaiarashi/docatlas/actions/workflows/ci.yml) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

One graph of your documentation, for AI agents and for people. The files are plain markdown.

- **Agents** query the graph on demand. It replaces one huge instruction file (`AGENTS.md`, `CLAUDE.md`) with small linked files: the agent loads a short index, then fetches only the section a task needs.
- **People** read the same graph as a static site, with API pages that docatlas makes from your source code. An API page has the same id for both.

It is one program that works offline: no server, no database, no Node. Only `docatlas update` uses the network.

## Start: a graph for agents

1. [Install](#install) `docatlas`.
2. Run `docatlas init` in the project folder. It creates `docs/agents/README.md` and registers the MCP server for your agent clients.
3. Add one markdown file for each topic, and link each from the index. Run `docatlas --root docs/agents check`.
4. Restart the agent client. More: [Use in a project](#use-in-a-project).

How the graph works:

- **Node**: a markdown file. Optional frontmatter: `title`, `when` (the trigger to read it), `tags: [a, b]`, `links: [id]`, `id`.
  Without frontmatter, the title is the first `# heading`, and a `**Read this when:** ...` line sets `when`.
- **Edge**: a markdown link to a `.md` file, a `[[wikilink]]`, or `links:` in frontmatter. Backlinks are computed.
- **Section**: each heading is addressable as `<id>#<slug>`.
- A link to an existing file outside the graph folder is external, not dangling.

## Start: API pages and a site

```text
sources ──index──> symbol index ──pages──> docs/api/*.md ──┐
                                                           ├──> map, search, get, links, check, serve
                             your guides in docs/**/*.md ──┴──build──> site/
```

1. Put a `docatlas.toml` at the top of the project:

   ```toml
   [project]
   name = "Atlas"

   [graph]
   root = "docs"          # guides and generated pages
   # api = false          # keeps the API pages out of agent search

   [[source]]
   language = "cpp"       # or csharp, lua, or the language of a [[plugin]]
   root = "source/{module}/include"

   [cpp]
   strip_macros = ["ATLAS_*_API"]

   [pages]
   out = "docs/api"       # inside [graph] root; commit this folder, it holds your notes
   ```

2. Run `docatlas generate` in any folder of the project. A second run changes no file.
3. Open `site/index.html`. The site needs no server and no network. Write notes between the `BEGIN HUMAN` and `END HUMAN` marks of a page: they survive each run.
4. For agents, run `docatlas --root docs init`, so that the MCP server gives them the guides and the API pages. Without `--root`, `init` uses `docs/agents`.

Commit `docs/`. Leave `.docatlas/` (the symbol index) and `site/` out of version control.

## Commands

```text
docatlas map                               one line per node: id | title | when
docatlas search <task text> [-n N]         ranked nodes and best sections (ids only, no content); -n, --limit: default 5
docatlas get <id>                          outline, links, backlinks
docatlas get <id>#<slug>                   one section
docatlas get <id> --full                   whole body
docatlas links <id>                        links and backlinks
docatlas check [--audience L]              exit 1 on a dangling link; warns on a missing `when`
                                           --audience: also fail on a link above level L
docatlas serve                             MCP server on stdio
docatlas init                              scaffold docs/agents and register the MCP server; options below
docatlas update [--check] [--version V]    update this binary from GitHub releases
               [--dir DIR] [--sha256 HASH]   or put a release into DIR, see "Pinned install"

docatlas generate                          index, pages and build in one command
               [--version V]                 build the sites as this version
               [--out-root DIR]              write the index and the sites below DIR
               [--strict]                    fail when a declaration cannot be read
               [--check]                     write nothing; exit 1 when a page would change
docatlas index [--out FILE] [--strict]                    extract the symbols of each [[source]] (`--out -` for stdout)
docatlas index --lang L --root DIR         extract one language from DIR, without docatlas.toml
docatlas index --plugin L                  run one [[plugin]] and print its symbols, to test it
docatlas pages [--index FILE] [--out DIR]  write API pages from a symbol index, keep the notes
               [--audience L]              only the declarations of this level; needs a separate --out
               [--prune]                   remove pages of gone symbols; keep the written ones
docatlas coverage                          report documentation coverage
               [--index FILE] [--pages DIR]
               [--module M] [--audience L] count only these modules, or this level
               [--by-module]               a table with one line for each module
               [--list-missing]            the symbols without a comment and without a note
               [--fail-on-undocumented]    exit 1 when a symbol has no note
docatlas build [--out DIR]                 build the site, or one for each [[output]]
               [--audience L]              only the site of this level
               [--strict-audience]         fail when public text names a left out symbol
               [--version V]               write to <out>/V/ and refresh the list of versions
               [--index FILE] [--templates DIR]
               [--out-root DIR]            each site into DIR/<name of the output>
               [--archive FILE.zip]        also pack the site into one file
docatlas serve-site --dir DIR              serve a built site on 127.0.0.1 and print the address
               [--port N] [--parent-pid P]   port 0 (default) takes a free one; end with process P
```

These work with every command:

- `--root DIR` is the folder of the graph. It reads `DOCATLAS_ROOT`. Without both, it is `[graph] root` of the nearest `docatlas.toml`, else `.`. Exceptions: `init` uses `docs/agents` without it, for `index --lang` it is the source folder, and `index` without `--lang`, `pages`, `coverage` and `generate` do not use it.
- `--no-api` keeps generated API pages out of `map`, `search` and `serve`. `get` with an exact id still works.
- `--help`, the same as `docatlas help <command>`.

`docatlas --version` prints the version of the program.

`generate`, `index`, `pages`, `coverage` and `build` take `--config FILE` for another `docatlas.toml`. An option wins over the file.

## Documentation platform

**Languages.** A project can mix them. Each `[[source]]` has one language:

| Language | Name | Reads | Settings |
| --- | --- | --- | --- |
| C++ | `cpp` | headers: `**/*.h`, `**/*.hpp` | `[cpp]`: macros to strip, access, namespaces |
| C# | `csharp` | `**/*.cs` with XML comments | `[csharp]`: access, namespaces |
| Lua | `lua` | `**/*.lua` with plain, LuaLS or LDoc comments | `[lua]`: access, folders for `require` |
| Any other | your name | what `include` says | `[[plugin]]` |

```toml
[[source]]
language = "csharp"
root = "tools"
module = "Tools"

[csharp]
access = ["public", "protected", "internal"]   # default: public, protected

[[source]]
language = "lua"
root = "games/{module}/scripts"

[lua.require_roots]
"/Shared/" = "games/Shared/scripts/"           # require("/Shared/net.lua")
```

**Plugins.** A program in any language can add a source language. docatlas starts it once without a shell, sends the list of files as JSON to stdin, and reads the symbols as JSON from stdout. A plugin for `cpp`, `csharp` or `lua` replaces the built-in extractor.

```toml
[[source]]
language = "flow-graph"
root = "content"
include = ["**/*.graph"]

[[plugin]]
language = "flow-graph"
command = ["python", "tools/flow_graph.py"]
```

A plugin runs with your rights, so read the `docatlas.toml` of a project that you do not know before you run `generate` or `index`. [docs/design/plugin-protocol.md](docs/design/plugin-protocol.md) is the protocol.

**Search.** The site has full-text search that runs in the browser from files. For agents, a guide ranks before the API pages unless the query names a symbol: `docatlas search connect to a server` finds the guide, `docatlas search Net::Client` finds the class.

**Audiences.** Mark declarations with your own macros, and build one site for each level. A site has nothing that is above its level:

```toml
[audience]
levels = ["public", "internal"]   # the most public level first
default = "internal"

[audience.macros]
public = ["MY_PUBLIC"]

[[output]]
name = "public"
audience = "public"
out = "site/public"

[[output]]
name = "internal"
audience = "internal"
out = "site/internal"
```

**Large sites.** Each page has the whole sidebar in it, so that it works without scripts. With thousands of pages, set `[site] sidebar = "lazy"`: one script draws the sidebar, and the pages stay small.

**Versions.** `docatlas build --version 1.2.0` writes the site to `site/1.2.0/` and refreshes the list of versions and the redirect in `site/`. Check out each tag and build it once: old versions stay as they are, and each page has a version switcher. Use one folder either with or without `--version`.

**Dependency map.** The page `_docatlas/map.html` ("Map" in the top bar) shows the links between documents, `#include` and `require` between files, which guide explains which symbol, and a heat map of the documentation coverage.

**Look.** `[site]` in `docatlas.toml` sets the title, logo, colours and extra CSS, and `[[site.nav]]` the groups of the sidebar. `--templates` or `[site] templates` names a folder with your own templates.

## Documents

| Document | Content |
| --- | --- |
| [config.md](docs/design/config.md) | Each key of `docatlas.toml` |
| [site.md](docs/design/site.md) | The site: addresses, templates, colours, search, audiences, versions, map |
| [pages.md](docs/design/pages.md) | API pages, notes, `needs-review`, coverage |
| [symbol-index.md](docs/design/symbol-index.md) | The JSON symbol index and the rules for each language |
| [plugin-protocol.md](docs/design/plugin-protocol.md) | How to write an extractor |
| [overview.md](docs/design/overview.md) | How the parts work together, for contributors |
| [RELEASE-NOTES-1.2.0.md](docs/RELEASE-NOTES-1.2.0.md) | Release 1.2.0: what is new, how to upgrade, known limits |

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
- `cargo install --git https://github.com/kasaiarashi/docatlas --locked` (builds from source). It needs a C compiler, for the grammars of C++, C# and Lua and for the TLS library of `docatlas update`. Each grammar has a Cargo feature (`lang-cpp`, `lang-csharp`, `lang-lua`, all on by default): `cargo install --git https://github.com/kasaiarashi/docatlas --locked --no-default-features --features lang-cpp` builds with one language. Without any feature, plugins still work.
- `cargo binstall --git https://github.com/kasaiarashi/docatlas docatlas` (prebuilt binary through [cargo-binstall](https://github.com/cargo-bins/cargo-binstall)).

Check the install with `docatlas --version`.

## Update

```text
docatlas update            install the latest release (checksum verified)
docatlas update --check    report whether a newer release exists
docatlas update --version 1.0.0   install a specific version
```

### Pinned install for build systems

A build should not depend on what a person has installed. Put one version into a folder of the project:

```sh
curl -fsSL https://raw.githubusercontent.com/kasaiarashi/docatlas/main/install.sh | DOCATLAS_VERSION=1.3.0 DOCATLAS_INSTALL_DIR=build/tools sh
```

```powershell
$env:DOCATLAS_VERSION="1.3.0"; $env:DOCATLAS_INSTALL_DIR="build\tools"; $env:DOCATLAS_NO_PATH="1"; irm https://raw.githubusercontent.com/kasaiarashi/docatlas/main/install.ps1 | iex
```

With a docatlas at hand, `docatlas update --version 1.3.0 --dir build/tools` does the same. Each release has a `.sha256` file next to each archive, which the scripts and `update` check. To fix the bytes in your repository, give the hash of your platform's archive: `--sha256 <hash>`.

If you installed with `cargo install`, update with `cargo install --git https://github.com/kasaiarashi/docatlas --locked --force` instead.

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

Ranking uses idf-weighted token matches: title 5, tags 4, `when` 4, headings 3, body log-scaled. A generated API page counts a quarter unless the query names its symbol. The agent commands need no index file, no network and no embeddings.
Source: `src/graph.rs` (model, parsing, links), `src/search.rs` (ranking), `src/render.rs` (text output), `src/mcp.rs` (stdio server). [overview.md](docs/design/overview.md) lists the modules of the platform.

## License

MIT. See [LICENSE](LICENSE).
