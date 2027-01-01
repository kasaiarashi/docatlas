# docatlas 1.2.0

The complete list of changes is in [CHANGELOG.md](../CHANGELOG.md).

## What is new

docatlas was a markdown graph for AI agents. Now it is a documentation platform as well: it reads the symbols of your source code, writes API pages that keep your notes, and builds a static site. People and agents use the same pages with the same ids.

- **One command.** `docatlas generate` reads `docatlas.toml` and runs `index`, `pages` and `build`. A second run changes no file.
- **Languages.** C++ headers, C# and Lua are built in. Any other language works through a [plugin](design/plugin-protocol.md): a program that reads a file list and prints symbols as JSON.
- **API pages that keep notes.** The program owns the signature, the comment and the member list. Your text stays. A changed declaration sets `needs-review`, and notes of removed symbols are kept. `docatlas coverage` counts what is documented.
- **A static site.** Navigation, full-text search, light and dark themes, code colours. It opens from the disk and needs no server, no Node and no network.
- **Audiences.** Mark declarations with your own macros and build one site for each level. A public site leaves out everything above its level, also in search, links and the map.
- **Versions.** `docatlas build --version 1.2.0` adds a version with a switcher.
- **Dependency map.** Documents, includes, the guides that explain a symbol, and a heat map of the coverage.
- **Agents.** `search` and the MCP tools find a class page like a guide. A guide stands first unless the query names a symbol. `--no-api` hides the API pages.

## Upgrade from 1.1.1

1. Install as before: the scripts or `docatlas update`. To build from source: `cargo install --git https://github.com/kasaiarashi/docatlas --locked --force`. It needs a C compiler, as before, and compiles longer because of the grammars.
2. You need no change in your files. Commands, options, MCP tools, node ids and `init` entries stay. A project without `docatlas.toml` and without API pages works as before.

The output differs from 1.1.1 in these cases only:

| Case | Now |
| --- | --- |
| A link in inline code, such as `` `[[x]]` `` | Is no link. `check` reports fewer dangling links. |
| A code fence inside a longer fence, or with the other character | Stays code until its own end. Headings in it are no sections, and headings behind it are found. |
| A `docatlas.toml` above the current folder, no `--root` | Its `[graph] root` is the folder of the graph. |
| A `--root` that does not exist | The error also names the current folder. |

To start with the platform, see "Start: API pages and a site" in the [README](../README.md).

## Known limits

**Languages**

- Rust, TypeScript and Python have no built-in extractor yet. Use a plugin.
- C++ reads headers and does not run the preprocessor. Name the macros of your project in `[cpp]`.

**Versions**

- Any suffix makes a version a preview, also `2.0.0.post1` of Python, which counts as older than `2.0.0`.
- A version name has only letters, digits, `.`, `-` and `_`. So it cannot have a `+`.
- `generate` has no `--version`: use `index`, `pages` and `build --version`.

**Site**

- A page in no `[[site.nav]]` group is found only with the search filter "All".
- A `folder` or an item of `[[site.nav]]` in another form (`guides/`, `guides/connect.md`) matches nothing and gives no message. Write `guides` and `guides/connect`.
- Files that raw HTML names only in `poster`, `srcset` or `data` are not copied into the site. `href` and `src` are.
- A linked file at the address of a file that the build makes is not copied, with a warning. At the address of a page that the site leaves out, it is not copied and there is no warning.
- A hand-written link to the list of a folder that is above the audience (`vault/index.html`) stays in the public site as a dead link, with the folder name that the author wrote.

**Audiences**

- The gate works on the ids and links that docatlas knows. It cannot know a secret that a person writes into the prose of a public page. `--strict-audience` finds the names of gated symbols there. Look at a public site before you publish it.

**Plugins**

- A plugin runs with your rights. Read the `docatlas.toml` of a project that you do not know before you run `generate` or `index`.

## Numbers

Measured on an Apple M2 Pro with a release build, on a project with 1,798 C++ headers, 905 C# files and 54 Lua files:

| What | Result |
| --- | ---: |
| `index`, 57,742 symbols | 3.6 s |
| `pages`, nothing to change | 3.5 s |
| `build`, two sites with 13,480 and 11,479 pages | 16.7 s |
| Program size, macOS arm64 | 15,313,712 bytes (1.1.1: 2,456,736) |
