# docatlas platform: overview

docatlas turns source code and markdown into one graph. People read the graph as a static site. Agents read the same graph with the commands and the MCP server.

## Data flow

```text
source files ──> extract / plugin ──> index ──> symbols.json
                                                    │
                                                  pages ──> <graph>/api/*.md ──┐
                                                                               ├──> graph ──> map, search, get, links, check, serve
                                                hand-written <graph>/**/*.md ──┘      │
                                                                                      └──> build ──> site/
```

1. `docatlas index` reads source files and writes the **symbol index** ([symbol-index.md](symbol-index.md)). Built-in extractors handle C++, C# and Lua. An external program handles every other language ([plugin-protocol.md](plugin-protocol.md)).
2. `docatlas pages` reads the symbol index and writes one markdown page per qualified name ([pages.md](pages.md)). Human notes in the pages survive.
3. The pages are ordinary **graph nodes**: the file `<graph>/api/Atlas.Net.Client.md` has the id `api/Atlas.Net.Client`.
4. `docatlas build` renders every node into a static site ([site.md](site.md)). The address of a page is its node id plus `.html`.
5. `docatlas.toml` configures all steps ([config.md](config.md)).

Each arrow is a file format. A step reads only files, never the memory of another step.

## Modules

| Module | Content |
| --- | --- |
| `src/symbols.rs` | Types and checks of the symbol index |
| `src/config.rs` | `docatlas.toml` |
| `src/graph.rs`, `search.rs`, `render.rs`, `mcp.rs` | Graph and agent commands |
| `src/index/` | Finds source files, runs extractors, merges, sorts, writes the index |
| `src/extract/` | One file per built-in language: source text in, unmerged symbols out |
| `src/plugin/` | Runs external extractors |
| `src/pages/` | Page writer, comment to markdown, coverage |
| `src/depmap/` | Data of the dependency map |
| `src/site/`, `templates/`, `assets/` | Static site |

## Rules for every module

1. **Language-neutral core.** `src/extract/<language>.rs` knows a language. Outside it, only the resolution of imports (`src/index/merge.rs`) and the names and colours of the site (`src/site/lang.rs`, `highlight.rs`) do. Names of one project (macros, folders, audience names) are configuration.
2. **Deterministic.** Equal input gives equal bytes. Sort by bytes, not by locale. Write no time, no absolute path, no random value and no crate version. Do not iterate a `HashMap` into output.
3. **UTF-8, `\n`, no BOM** on output. Input can have a BOM and `\r\n`.
4. **Write only on a change.** Compare first, then write, so that a second run touches no file.
5. **Offline.** No step uses the network.
6. **No panic on bad input.** Name the file and the reason, and exit with 1.
7. **Never delete a file that docatlas did not write.**

## Commands

| Command | Reads | Writes | Milestone |
| --- | --- | --- | --- |
| `docatlas index` | sources | symbol index | M1 |
| `docatlas pages` | symbol index, old pages | pages | M2 |
| `docatlas coverage` | symbol index, pages | report on stdout | M2 |
| `docatlas build` | graph, optional symbol index | site | M3 |
| `docatlas generate` | `docatlas.toml` | all of the above | M3 join |

Exit codes: 0 success, 1 the work failed, 2 wrong use or not implemented.
A command-line option wins over `docatlas.toml`, which wins over the default.

The global option `--root` keeps its meaning (the graph folder) for `build` and the agent commands. For `docatlas index` it is the source folder, and it is used only together with `--lang`. `pages` ignores it. `--root` can also come from `DOCATLAS_ROOT`, so `index` without `--lang` must ignore it.
