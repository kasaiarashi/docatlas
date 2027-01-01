# docatlas.toml

`src/config.rs` holds the types and `tests/fixtures/docatlas.toml` is an example with most keys. Every key is optional. An unknown key is an error, so that a typing mistake does not pass without a message.

- The file is the nearest `docatlas.toml` in the current folder or above it (`config::find`), or `--config <file>`.
- The agent commands do not need it. With it, they take `[graph] root` when there is no `--root`, and they obey `[graph] api`. With `--root`, the file nearest to that folder counts, and a damaged file is only a warning.
- Every path is relative to the folder of the file and uses `/`.
- A **glob** has `*` (no `/`), `**` (any folders) and `?`. It matches the path relative to the source root, case-sensitive.
- A **name pattern** (macros, namespaces) has only `*`.

## Keys

### `[project]`

| Key | Default | Meaning |
| --- | --- | --- |
| `name` | folder name | Used where `[site] title` is empty. |
| `version` | empty | The label in the top bar when no `--version` and no `[versions]` is given. |

### `[graph]`

| Key | Default | Meaning |
| --- | --- | --- |
| `root` | `docs` | The folder of the graph. |
| `api` | `true` | `false` (or the option `--no-api`) keeps nodes with the key `symbol` out of `map`, `search` and the MCP tools. `get` with an exact id still works. |

### `[[source]]`

| Key | Default | Meaning |
| --- | --- | --- |
| `language` | required | `cpp`, `csharp`, `lua`, or the language of a `[[plugin]]`. `rust`, `typescript` and `python` are reserved for later. |
| `root` | required | Source folder. One path segment can be `{module}`: `source/{module}/include` matches each folder there and gives the module name. |
| `module` | empty | The module name when `root` has no `{module}`. |
| `include` | by language | Globs. Defaults: `**/*.h` and `**/*.hpp`; `**/*.cs`; `**/*.lua`. A plugin language has no default and needs this key. |
| `exclude` | empty | Globs. Wins over `include`. Folders that start with `.`, `target` and `node_modules` are never read. |
| `audience` | `[audience] default` | The level of a declaration without a mark. |

`header` of a symbol is the path below the resolved `root`.

### `[[source.override]]`

Changes the level of some files of the source above it. All given conditions must match. The last matching override wins.

| Key | Meaning |
| --- | --- |
| `modules` | Module names. |
| `headers` | Globs. |
| `headers_not_in` | A text file with one header per line. Matches the headers that the file does **not** list, for example the ones that a release does not ship. |
| `audience` | The level. Required. |
| `force` | `true` also replaces the level of marked declarations. Default `false`. |

### `[cpp]`

| Key | Default | Meaning |
| --- | --- | --- |
| `strip_macros` | empty | Export and attribute macros. Removed before the parse and from signatures, with their arguments when they have some. |
| `deprecated_macros` | empty | Like `strip_macros`, and they set `deprecated`. The first string argument is the message. `[[deprecated("...")]]` always counts. |
| `public_macros` | `*` | Only these macros get an entry. |
| `exclude_macros` | `_*`, `*_H`, `*_HPP`, `*_H_`, `*_INCLUDED` | Wins over `public_macros`. |
| `exclude_namespaces` | `*detail` | Compared without regard to case. |
| `access` | `public`, `protected` | The member access levels to list. |
| `max_value_lines` | `8` | A longer initial value is left out of a signature. |
| `comment_skip` | `Copyright (c)`, `SPDX-`, `NOLINT`, `clang-format on`, `clang-format off` | Comment lines that start with one of these texts are dropped. |

Macros in `[audience]` need no entry in `strip_macros`. Another language gets a table of its own when an option is needed.

### `[csharp]` and `[lua]`

| Key | Default | Meaning |
| --- | --- | --- |
| `csharp.access` | `public`, `protected` | Access levels to list, for types and members. Add `internal` for the code of a program. |
| `csharp.exclude_namespaces` | empty | Name patterns. |
| `csharp.comment_skip`, `lua.comment_skip` | `Copyright (c)`, `SPDX-` | As in `[cpp]`. |
| `lua.access` | `public`, `protected` | Access levels to list. `private` adds local functions. |
| `lua.require_roots` | empty | Table: prefix of a `require` name to a folder of the project. The longest prefix wins. `{module}` is the module of the file with the `require`. Example: `"/Game/" = "Games/{module}/Content/"`. |

### `[audience]`

| Key | Default | Meaning |
| --- | --- | --- |
| `levels` | `public`, `internal` | Any names, the most public one first. |
| `default` | `public` | For declarations without a mark. |
| `page_default` | the last level | For markdown pages without `audience:`. The strict default prevents a leak. |
| `macros` | empty | Table: level to macros that mark one declaration. |
| `file_macros` | empty | Table: level to macros that stand alone on a line and mark a file. |
| `strict_ignore` | empty | Names of left out symbols that the warning and `--strict-audience` do not look for, such as `main`. Write the qualified name. |

A site for a level shows this level and all more public ones.

### Audience rules

With the levels `public`, `internal` (`default = "internal"`):

- A mark on a class or struct gives its level to all its members.
- A marked member of an unmarked class does not publish the class. The page has the level of the class, so the public site leaves the **whole page** out, with the marked member. Mark the class, and the members that must stay internal.
- A markdown page without `audience:` has the level of `page_default`. `audience: public` in the front matter sets it for one page.
- `docatlas check --audience public` lists each link from a page of the public site to a page that the site leaves out, and exits with 1. It compares the levels of pages, not of members or sections.
- `--strict-audience` looks for the qualified names of left out symbols in the text of the pages. A name of one word does not count inside a file name, a path or a compound (`main.cpp`, `origin/main`, `main-loop`).

When the file has no `[audience]` table, the project has no secrets, and `page_default` is `public` (`Audience::page_level`). The site shows audience badges only when at least one page or member is not on the most public level.

### `[index]` and `[pages]`

| Key | Default | Meaning |
| --- | --- | --- |
| `index.out` | `.docatlas/symbols.json` | The symbol index. It can stay out of version control. |
| `pages.out` | `docs/api` | The pages. They belong in version control, because they hold the notes. The folder must be inside `[graph] root`, or the pages are no nodes. |

### `[site]`

| Key | Default | Meaning |
| --- | --- | --- |
| `out` | `site` | Output folder when there is no `[[output]]`. |
| `title` | `[project] name` | Brand text and page titles. |
| `description` | empty | Meta description and landing text. |
| `logo`, `favicon` | empty | Image files. They are copied. |
| `home` | `index`, then `README` | Node id of the start page. |
| `base_url` | empty | Only for `sitemap.xml` and canonical links. The links between pages stay relative. |
| `templates` | empty | Folder with templates that replace the built-in ones. |
| `css` | empty | Files that load after the built-in style. |
| `theme.dark`, `theme.light` | empty | Tables: token name without `--` to a CSS value. See [site.md](site.md). |
| `show_review` | `true` | Shows the badge of `needs-review`. |
| `exclude` | empty | Globs of node ids that get no page. A link to such a node becomes its text. |
| `sidebar` | `full` | `full` writes the sidebar into each page. `lazy` writes it once (`_docatlas/sidebar-data.js`) and a script draws it: much smaller sites, but no sidebar without scripts. |
| `gated_links` | `text` | What stays of a link to a page that the build leaves out: `text` keeps its text, `mark` adds the label `not in this edition` without the name of the target. |

### `[[site.nav]]`

One group of the sidebar. Without any, docatlas makes one group for each top folder.

| Key | Default | Meaning |
| --- | --- | --- |
| `title` | required | Head of the group. |
| `folder` | empty | All nodes below this folder of the graph. Without a `/` at the end: `guides`, not `guides/`. |
| `items` | empty | Node ids that come first, in this order. Without `.md`: `guides/connect`. |
| `collapsed` | `false` | Starts closed. |
| `tab` | `false` | Also a tab in the top bar. |

A `folder` or an item in another form matches nothing, and docatlas gives no message. A page that no group has is still in the site, but the search finds it only with the filter "All".

### `[versions]`

| Key | Default | Meaning |
| --- | --- | --- |
| `list` | empty | Version names, newest first. |
| `latest` | newest release | The target of the redirect at the root. It counts when that version has a folder and is not older than the latest of the existing `versions.json`. See [site.md](site.md#versions), rule 7. |

Builds with and without `--version` need separate output folders: a build without it replaces the redirect at the root with a start page, and warns when the folder holds `versions.json`. Set `[site] base_url` so that the link in the root `404.html` works from every depth.

A release job checks out each tag and runs `docatlas build --version <tag>` (and `docatlas index` / `docatlas pages` on that tree when needed). `docatlas generate --version <tag>` does all three steps.

### `[[output]]`

One site for one audience: `name`, `audience`, `out` (all required) and `title`. `docatlas build` builds all of them. `docatlas build --audience <level>` builds one, and `--out` gives another folder. Two outputs cannot share a folder, and none can be inside another.

`docatlas build --strict-audience` fails, with exit code 1, when the text of a page names a symbol that its audience leaves out, or when there is no symbol index to check it with (for a level that is not the last one). All outputs are checked before the first is written. Without the option it warns.

### `[[plugin]]`

`language` and `command` (a list: program, then arguments) are required. `timeout_seconds` is 60 by default. `[plugin.options]` is a table of strings that goes to the plugin. See [plugin-protocol.md](plugin-protocol.md).

## Example with audiences

The names below are values of one project. No code of docatlas contains them.

```toml
[graph]
root = "docs"

[[source]]
language = "cpp"
root = "source/{module}/public"
audience = "public"

[[source.override]]
modules = ["Admin"]
audience = "internal"

[[source.override]]
headers_not_in = "release-headers.txt"
audience = "internal"
force = true

[cpp]
strip_macros = ["MY_*_API", "MY_NODISCARD", "MY_FORCEINLINE"]
deprecated_macros = ["MY_DEPRECATED", "MY_DEPRECATED_*"]
public_macros = ["MY_*"]
exclude_macros = ["*_API"]

[audience]
levels = ["public", "internal"]
default = "internal"

[audience.macros]
public = ["MY_PUBLIC"]
internal = ["MY_INTERNAL"]

[audience.file_macros]
public = ["MY_PUBLIC_HEADER"]

[pages]
out = "docs/api"
```
