# Static site

`docatlas build` writes the site. One binary, no Node, no network at build time or in the browser. the HTML, CSS and JavaScript are new code, and no logo or font is copied.

## Addresses

1. The page of the node `guides/connect` is the file `guides/connect.html`. **The address is the node id plus `.html`.** Upper and lower case stay.
2. Every link is relative (`../api/Atlas.Net.Client.html`), so the site works from `file://`, from a web root and from a subfolder.
3. Percent-encode each path segment in a link. A node id with an empty segment, `.`, `..`, a character that Windows forbids (`< > : " | ? * \`) or a leading `/` is an error that names the file.
4. Two ids that differ only in case are an error.
5. An anchor is the slug of `Node::sections`, so `get <id>#<slug>` and `<id>.html#<slug>` name the same text. A heading that a layout does not show gets an empty `<a id="slug">` where its content went. The renderer never computes a slug.
6. `index.html` shows the home node ([config.md](config.md), `home`). That node also has its own page. Without a home node, the page is a landing page with the site title, the description and one card for each navigation group.
7. `<folder>/index.html` shows the node `<folder>/index`, else `<folder>/README`, else a generated list of the pages below the folder.
8. docatlas writes its own files below `_docatlas/`. A node id that starts with `_docatlas/` or equals `404` is an error.

```text
site/
  index.html  404.html  .nojekyll  .docatlas-files.json
  guides/index.html  guides/connect.html
  api/index.html     api/Atlas.Net.Client.html
  _docatlas/style.css  _docatlas/site.js  _docatlas/theme.js
  _docatlas/nav.js
  _docatlas/search/meta.js  terms/<shard>.js  docs/<n>.js
  _docatlas/map.html  _docatlas/map.js  _docatlas/map-data.js
```

`.nojekyll` lets GitHub Pages serve a folder that starts with `_`.
`404.html` is the one page that can load at any depth, so it has its style inline and links to `[site] base_url`, or to `/`.

**Old files.** `.docatlas-files.json` lists the files of the last build. The next build deletes only listed files that it does not write again. Files of other programs stay.

**Images and downloads.** The target of a relative link or image that is an existing file and not markdown is copied to the same relative path when it is below the graph root. The renderer collects these files, so each form of link counts (with a title, `<a b.png>`, `a%20b.png`, a reference, a link around an image, `href` and `src` of raw HTML), and only what a page of this build links: no path in code or in a comment, and no file of a gated page. A link to a file outside the root becomes its text with the path in `<code>`. A relative link to a missing file is a warning that names the page and the path, and the exit code stays 0. A link to an existing folder gives none. `docatlas build` prints each warning about a page once, also when the page is shown at two addresses (the start page, a `README` as the page of its folder) or in several sites. `docatlas check` is the place that fails.

**Made files win.** A linked file never replaces a file that the build makes: a page, a folder list, `index.html`, `404.html`, `sitemap.xml` (with a `base_url`), `.nojekyll`, `.docatlas-files.json`, the logo, favicon and `css` files, and everything below `_docatlas/`, in a version folder too. A build without `--version` into a folder that holds versions also keeps `versions.json`, `versions.js` and the version folders. Upper and lower case count as equal on every system, because macOS and Windows would overwrite the file. The link stays as written and opens the made file, and one warning names the linked file, unless both files are the same (a logo that a page shows too). A file with the address of a page that the audience gate or `[site] exclude` leaves out, or of the list of a folder of such a page, is not copied either. That gives no warning, because it would name the page.

## Data must load from file://

A browser blocks `fetch()` and ES modules on `file://`. So:

1. Every data file is a classic script with one call: `docatlas.load("search/meta", {...});`
2. `site.js` defines `docatlas.load` and adds a `<script src>` element when it needs a file.
3. No `type="module"`, no `fetch`, no `import()`.

A test searches the output for these words.

## Layouts

Templates are files with slots, not programs. `{{ name }}` is a slot. Rust fills it with finished HTML and escapes all text before that. An unknown slot name in a template is an error. There are no loops or conditions: a list is built in Rust. `[site] templates` or `--templates` gives a folder; a file there replaces the built-in file with the same name.

| Template | Used for | Slots besides those of `base.html` |
| --- | --- | --- |
| `base.html` | Frame of every page | `title`, `description`, `root` (relative path to the site root, ends with `/` or is empty), `section`, `head`, `topbar`, `sidebar`, `main`, `toc`, `search`, `body_class` |
| `doc.html` | A guide node | `breadcrumbs`, `badges`, `heading`, `content`, `prev_next`, `related` |
| `api.html` | A node with the key `symbol` | `breadcrumbs`, `badges`, `heading`, `kind`, `meta`, `content`, `related` |
| `list.html` | Folder and module lists | `breadcrumbs`, `heading`, `content` |
| `home.html` | Landing page without a home node | `heading`, `description`, `actions`, `cards` |
| `map.html` | Dependency map | `heading`, `content` |
| `404.html` | Not found | `home` |

Files in the repository: `templates/*.html`, `assets/style.css`, `assets/site.js`, `assets/theme.js`, `assets/map.js`. `include_str!` puts them into the binary.

## Components to clone

| Component | Behaviour |
| --- | --- |
| Top bar | 56 px, stays at the top. Left: logo and title, a label with the audience (when the project has more than one `[[output]]`, or more than one level and an `[audience]` setting or a level mark), the version label or switcher. Right: search button with `Ctrl K` (`⌘K` on a Mac), tabs of the groups with `tab = true`, theme button. The tab of the open section is active. Tabs hide below 900 px. |
| Sidebar | 290 px, own scroll bar. A filter field on top. Groups with an upper-case head and a chevron that opens and closes them. The open page has the accent colour and a left bar. The filter searches titles, shows matches in closed groups too, and hides the rest. |
| Breadcrumbs | `Home / Guides / Connect to a server`. The last part is text. API: `Home / API Reference / <module> / <symbol>`. |
| Table of contents | 240 px at the right, title "On this page", heading levels 2 to 4 with 0.75 rem of indentation per level. An `IntersectionObserver` marks the open section. Hidden below 1024 px and when it is empty. |
| Callout | Left bar, icon, upper-case title. `note`, `tip`, `important`, `warning`, `caution`. Each kind has its own icon (inline SVG) and its own colour (`callout-*`) for the bar, the icon and the title. |
| Theme button | Sun and moon icon. The choice is stored under the key `docatlas-theme`. Without a choice the site follows the system. `theme.js` runs in the head before the first paint. |
| Search | A dialog over a dark layer, 640 px, filter tags for each group, results with title and marked text. |
| Module list | A table: symbol, kind, audience badge, header. |
| API overview | A table: module, number of symbols. |
| Cards | A grid with columns of at least 280 px. |

Also: previous and next links in the order of the sidebar, a skip link, visible focus rings, a menu button that opens the sidebar below 768 px, a print style without bars, and the related panel.

Accessibility: `<header>`, `<nav aria-label>`, `<main id="da-content">` (each `id` of the layout starts with `da-`, so a heading "Content" keeps its own address), `<button aria-expanded>` for groups, `aria-current="page"`, `role="dialog"` with a focus trap, and no action that needs a mouse.

CSS class prefix: `da-`. Example names: `da-topbar`, `da-sidebar`, `da-toc`, `da-badge`, `da-callout-note`.

## Theme tokens

Custom properties on `:root` (light and dark). `[site.theme.dark]` and `[site.theme.light]` override them.

| Group | Tokens |
| --- | --- |
| Surfaces | `bg-primary`, `bg-secondary`, `bg-tertiary`, `bg-surface`, `bg-code`, `border-color`, `border-subtle` |
| Text | `text-primary`, `text-secondary`, `text-muted`, `text-link`, `text-link-hover` |
| Accent | `accent-primary`, `accent-hover`, `accent-subtle`, `accent-glow` |
| Callouts | `callout-note`, `callout-tip`, `callout-important`, `callout-warning`, `callout-caution` |
| Badges | `badge-public-*`, `badge-restricted-*`, `badge-review-*` with `bg`, `border`, `text` |
| Code | `code-keyword`, `code-type`, `code-string`, `code-number`, `code-comment`, `code-function`, `code-macro` |
| Map | `map-node-doc`, `map-node-file`, `map-node-namespace`, `map-node-symbol`, `map-group`, `map-edge-link`, `map-edge-mentions`, `map-edge-import`, `map-edge-declared`, `map-coverage-low`, `map-coverage-high` |
| Size and font | `radius-sm`, `radius-md`, `sidebar-width`, `toc-width`, `header-height`, `font-sans`, `font-mono` |

The first line of `style.css` has the light tokens, and the second has the dark ones inside `@media not print`. So a printed page always has the light tokens, also from the dark theme, and `[site.theme.light]` counts in print. Each theme sets `color-scheme`, so scroll bars and form fields follow it.

Fonts are system fonts, so the site loads nothing from the network. The first audience level uses `badge-public-*`, and every other level uses `badge-restricted-*`.

## Large sites, archives and the local server

With `[site] sidebar = "lazy"` a page has only `data-current` and `data-section` on its empty sidebar, and `_docatlas/sidebar.js` draws the same list from `sidebar-data.js`. Both are plain scripts, so the site still works from the disk.

`build --archive` packs the folder of one site, with all its versions, with sorted names and no time of the computer.

`serve-site` listens on 127.0.0.1 only and prints one line, the address. It answers GET and HEAD for files that are really below the folder (also behind links), gives `index.html` for an address that ends with `/`, lists no folder, and refuses a `Host` other than `127.0.0.1` or `localhost`. With `--parent-pid` it ends when that process ends.

## Navigation tree

1. Groups come from `[[site.nav]]`, else one group for each top folder, in id order, with the folder name as a title (`error-codes` gives `Error codes`). Nodes at the root are in a first group with the site title. A group without a page in this build is left out everywhere (tab, card, sidebar, map, search), so a public site does not name it. A tab or card opens the head of its group, else the list of its folder, else its first page.
2. In a group: the nodes of `items`, then the nodes with `nav_order` (a whole number, low first), then the rest by title, then the subfolders in the same way. Equal values sort by id.
3. Front matter of a node: `nav_order: 2`, `nav_title: Short name`, `nav: false` (a page without an entry).
4. The home node and a `README` or `index` node of a folder are the link of the group head, not an entry.
5. **API group** (all nodes with the key `symbol`): "API Overview", then the modules by name. Only the open module shows its namespaces, and only the open namespace shows its symbols, at most 200, then a link "All symbols of <module>". A nested type stands below its outer type.
6. The sidebar of a page has only this open path of the API group. The rest is in `_docatlas/nav.js`, and the filter field loads it at the first key. With all entries in each file, a site with n API pages would have n² links.

Module pages are `api/_module/<module>.html`, generated lists. A symbol without a module belongs to `General`.

## Markdown

CommonMark with tables, task lists, footnotes and strikethrough. Raw HTML passes through. Smart punctuation is off, because it changes code words in comments.

- Callout: a quote whose first line is `[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]` or `[!CAUTION]`. Text behind the mark is the title. The body is markdown like all other text, and the next mark starts a new callout. In the search index, quotes and callouts have no marks and no link targets.
- `[[id]]` and `[[id|label]]` become links with the title of the node or the label.
- One `# heading` of a guide is the page title and is not shown again in the content: the heading that gave the page its title (no `title` in the front matter, or the same text), or else a `#` heading that nothing shown stands before. A heading in a quote or a list is never dropped. All other `#` headings stay, with their anchor. The parts of an API page (comments and notes) never hold the title, so nothing is dropped there, and each part takes the sections of its own lines.
- A code block gets `<pre data-lang="cpp">` and classes at build time: `hl-kw`, `hl-ty`, `hl-st`, `hl-nu`, `hl-co`, `hl-fn`, `hl-pp`. A language without a lexer shows plain text. `site.js` adds a copy button.

A heading of only signs (`## !!!`) has an empty slug in the graph. In the site its address is `section`, with a number when another section has that address.

Heading slugs come from `graph.rs`, which reads lines and not CommonMark. Match a rendered heading to a section by order. When both lists differ (a heading in a list, a `Setext` heading), the page stays valid, the heading gets no anchor, and the build prints a warning.

## API page

The input is the page file. With `--index`, or the file of `[index] out` when it exists, the symbol index adds data. A page must be complete without it.

1. Badges: audience, and "Needs review" when `needs-review: true` and `show_review`.
2. Heading: the qualified name, with the kind in small muted text.
3. Meta box: module, header (`#include <...>` for `cpp`, namespace and file for `csharp`, file for the others), audience. From the index: source file and line, base types with links, "Deprecated" with its message.
4. Signature, then the comment, then the human section of the symbol.
5. "Nested types".
6. "Members": first a table with the name (a link to the anchor) and the first sentence of the comment, then an entry for each member: a heading with the short name, the signature, the comment, the human section, and the return type from the index. The short name is the id without the qualified name of the page. For a function group, it is the id without the namespace.
7. An empty stub row and an empty parameter table are not shown.
8. `## Orphaned Symbols` is not shown and not in the search index. A build prints the number of pages that have it.
9. Text in a page that this layout does not know is a warning with the file name, and it is shown at the end, in the order of the file, each heading with its own anchor. No note is lost without a message. The layout has only what the page writer writes, matched as whole lines outside code fences and blocks: the title (a `#` heading that nothing stands before), `## Members`, `## Member Documentation`, `## Nested Types`, `### <member id>`, and the generated and human blocks. `## Orphaned Symbols` hides what follows it up to the next real heading of level 1 or 2 (rule 2 of the audience part says what is real). A line inside a comment is no layout and no heading. A mark without its end opens no block, and a fence without its end opens no code. A human block that the layout does not show is unknown text too: its id is no member of the page, or a block above has the same id.
10. A type name in a signature links to its page. Look up in this order: the scope of the page and each scope around it, then a name that is unique in the index of pages. Not found or not unique: no link.
11. "On this page" lists only the headings that have their address on the page. A member stands there once, and a heading that the layout does not show is not listed.

## Audience gating

`--audience <level>` builds the site of one level: nodes of this level and of more public levels. The default is the last level, so every page.

1. Leave a gated node out **before** the graph is linked. Then the navigation, the lists, the previous and next links, the search index, the map and `nav.js` cannot name it.
2. On a page that stays, leave out members with a less public level. The page file has no level for a member, so this needs the symbol index. **When a level is not the last one and no symbol index is found, the build stops with an error.** The entry of a left out member ends at the next heading of a member that the page lists or the next heading of level 1 or 2: loose text and other headings in it are left out with it. Only a real heading ends it: a line that the markdown parser reads as a heading of the page itself, from the start of the entry and also from the last block on. A line in code, in a fence without an end, in an HTML block, between the tags of an element such as `<details>`, or in a comment does not count, and in doubt the text stays out. The heading of a member with its human block directly below always counts, so a stray fence hides no other member. The orphaned symbols end by the same rule in every build. A human block outside the orphans whose id is no member of the page is left out of a build below the last level, with the entry of its heading, because nobody knows its level. The warning has only the name of the file.
3. A link to a gated node becomes its text. In a list or a table the text stays. This holds for markdown links, reference links, images (the alt text stays), wiki links and raw HTML (`href`, `src`, `data`, `srcset`, `poster`, `action`, `formaction` and `xlink:href` in any quoting, also written with character references), and for a link to a member or section that the build removed from a page that stays. An absolute address below `[site] base_url`, and an address from the root that starts with the path of `base_url`, count as links into the site, also with a version name in them. A wiki link without a label becomes `another page`, never the id, and so does an `<address>` link of this kind. With `[site] gated_links = "mark"` a label `not in this edition` stands behind the text, and it replaces `another page`; it never names the target. Excluded nodes (`[site] exclude`) follow the same rule. The build rewrites the markdown of the pages in memory before anything reads it, so HTML, search data, titles, heading slugs and short descriptions agree. Code blocks and inline code stay as written. A page must not repeat a secret name in its own text; the build cannot remove that. It warns when a page that stays names a gated symbol by its full qualified name (`warning: <file>:<line>: ...`), also as the start of a longer name (`A::Hidden::Nested` names `A::Hidden`; when the longer name is gated too, only that one is reported). `docatlas build --strict-audience` makes that an error that stops the build before it writes any site, also with several `[[output]]`. It is also an error when a level that is not the last one has no symbol index, because then nothing can be checked. A name that a shown symbol shares (an overload) is no secret.
4. A nested type or a base type that is gated is left out of its lists.
5. An unknown level in a page is an error that names the file. A page whose symbol is not in the index is left out of such a build with a warning, because nobody knows its level.
6. The test: for each gated symbol of the fixture, no file of the public build contains its qualified name.
7. HTML comments of authors are left out of the HTML and the search data of **every** build, because authors put internal remarks there. A comment in code stays. The marks of the page format (`BEGIN GENERATED` and the others) are read as before. A comment without an end that starts a line hides the rest of the page or of the note. A removed part changes no block of the markdown, because a neutral part of the same kind stands in its place until the HTML is made: an empty comment for a comment, a tag with the same element name and the same lines for a tag (`<img x=U+E002>`; a start tag also for `</a>`), a definition that nothing uses for a link definition (`[U+E002]: U+E002`), and the bare character U+E001 where only text was, such as an image without alt text. U+E002 stands only inside this neutral markup and U+E001 only outside, so no text of the author beside a removed part can be taken for a part of it. Where `*`, `_` or `~` stands directly beside a removed link or image, an empty comment stands between them, because the parser reads emphasis by the characters beside its marks; at the start of a line it would begin an HTML block, so there it is left out. A heading that has nothing left has the address `section`, no entry in the table of contents and the page title in the search results; a page title with nothing left is the page id. With `gated_links = "mark"` the label is in the neutral tag. Each output takes all of this out. The gate reads the changed page again until nothing changes, so that code of the source cannot become live HTML.

The fixture has a gated page (`guides/debug-network`), a page without front matter (`reference/glossary`), a gated symbol (`Atlas::Net::PacketHeader`), and gated members on public pages (`Atlas::Net::Client::InjectLoss(float)`, `Atlas::ErrorCode::Corrupt`, the overload of `Atlas::Math::Lerp` with `double`). No public guide names them.

## Search index

Built with the site. The unit of a result is a **section** (a heading with the text up to the next heading), so a result opens `<id>.html#<slug>`. A member of an API page is one section: the declaration with its notes. The headings "Members", "Nested Types" and "Member Documentation" are no results, unless loose text of a person stands directly below them. Each other heading of an API page that has its own `id` on the page is a section of its own: in a comment, in a note, and in a chapter behind the members. Loose text belongs to the section that it stands in. The orphaned symbols are in no search data, and the audience gate runs first, so a public build has nothing of a left out member.

| File | Content |
| --- | --- |
| `search/meta.js` | `{"v":2,"sections":n,"chunk":128,"groups":[...],"shards":[...],"pages":[[id, title, group, api, sections],...],"bytes":n}`. The sections of a page have following numbers, so a client finds the page of a section by adding the counts. `group` is the position in `groups`: the first group that lists the page in `items`, else the first with its folder. It is -1 for a page in no group, which only the filter "All" shows; the start page is in a group only when `items` names it (without `[[site.nav]]`, the group with the site title has all pages at the root). `api` is 1 for a symbol page. `bytes` is the size of the other search files. |
| `search/terms/<shard>.js` | `{"client":{"term":[[sectionΔ, impact],...], ...}}`: stemmed terms with the same first two characters. Keys sorted by byte order. `sectionΔ` is the gap from the previous posting of that term. |
| `search/docs/<n>.js` | 128 sections: `[slug, heading, text]`. `text` has at most 600 characters and ends at the next heading. `slug` is always an `id` of the page. It is empty for the page itself, because the title has no `id`; a heading of a guide without an `id` takes the slug of the section above it. |

1. **Tokens**: split at each character that is not a letter or digit, lower case. Also split a name at case changes and keep the whole name: `ClientOptions` gives `clientoptions`, `client`, `options`. Drop tokens with one character.
2. **Stem**: remove an English plural (`ies` to `y`, `es` after `s x z ch sh`, `s` but not `ss` and `us`) from words of four letters or more. The same few lines exist in Rust and in JavaScript, and one table in `tests/fixtures/stem.txt` tests both. A larger stemmer is a change of S2 when its ranking tests need it.
3. **Impact**: BM25 with k1 = 1.2 and b = 0.75 over the weighted term count: page title 8, heading 5, `tags` and `when` 4, body 1. Multiply by the idf and by 16, round, at least 1. The client only adds numbers.
4. **Query**: every token must match, else fall back to any. The last token also matches as a prefix with 60 % of the impact. A token of five letters or more without a match takes terms of its shard with edit distance 1 and 40 %.
5. **Order**: sum of the impacts, then the section number. At most 3 sections of a page. An API section gets 70 %, so that a guide stands before 3,000 class pages for a task query, but not when the query equals its symbol name.
6. The first use loads `meta.js`, one shard for each token and the chunks of the first 10 results. S2 measures it for 5,000 pages (goal: below 1 MB) and records it.
7. The keys of a shard file are sorted by bytes. The shard name of characters outside `a-z0-9` is `_` plus their hex code points.

S2 can change this format when a measurement shows a better one. It then edits this section.

## Versions

One build gives one version. `docatlas build --version 1.2.0` (added in M5) writes to `<out>/1.2.0/`. Each version is a complete site, built from its own tag, and an old version is never built again.

```text
site/
  index.html      redirect to the latest version
  404.html        GitHub Pages uses only the one at the root
  .nojekyll       GitHub Pages reads it only at the root; without it the _docatlas folders are left out
  versions.js     docatlas.load("versions", {"latest":"1.2.0","list":["1.2.0","1.1.0"]});
  versions.json   the same data for other programs
  1.2.0/  1.1.0/
```

1. The page loads `versions.js` from the site root, so an old build shows versions that came later.
2. The switcher opens the same node in the other version. Each version has its list of pages in `nav.js`. When the page does not exist there, the switcher opens the start page.
3. A version that is not the latest shows a bar with a link to the latest. The page holds the version as a text label. The script replaces it with the switcher, so without JavaScript or without `versions.js` the label stays. After Back, the switcher shows the version of the page again.
4. Without `[versions]` and `--version`, the site is directly in `<out>`, and the version is a label.
5. The version name is a folder name: letters, digits, `.`, `-` and `_`. Names that start with a dot and names that the root uses (`index.html`, `versions.js`, `versions.json`, `404.html`, `_docatlas`; case does not count) are errors. The check comes before any write.
6. Each version folder has its own `.docatlas-files.json`. A build of one version never deletes or changes a file of another one. The files at the root are written again.
7. An old tag has an old docatlas.toml. So the list at the root is the union of the existing `versions.json`, `[versions] list` and the version of this build, without versions that have no folder. A `versions.json` that cannot be read is an error that stops the build before anything is written.
   - Order: one leading `v` or `V` before a digit does not count. Runs of digits compare as numbers (`1.10.0` is newer than `1.9.0`, `rc10` than `rc2`), `1.2.0-rc1` stands before `1.2.0`, and names that do not start with a number (`main`, `dev`) are older than all numbered ones. Equal keys (`1.2`, `1.2.0`) fall back to the name, so the order of the builds does not change the list.
   - A suffix is what stands behind the first `-`, or from the first letter behind the numbers: `2.0.0rc1`, `2.0.0b2` and `1.2beta` are previews like `2.0.0-rc1`.
   - `latest` is always a name of the list. It starts as the newest release (a numbered version without a suffix), or the newest of all when there is no release.
   - The `latest` of the existing file wins over an older result, unless it has a suffix and a release exists.
   - `[versions] latest` wins over both when it is in the list and not older than the `latest` of the existing file. So an old tag cannot move it back, and a project can keep `1.0.0` as latest while `2.0.0` is a preview.
8. With `[[output]]`, each output has its own version folders and its own list.
9. Builds with and without `--version` need separate folders. A build without it warns when the folder holds `versions.json`.

## Dependency map

`_docatlas/map-data.js` holds the data of the build. The audience filter applies first.

```json
{
  "v": 1,
  "nodes": [
    { "id": "guides/connect", "type": "doc", "title": "Connect to a server", "group": "Guides" },
    { "id": "file:source/Net/include/atlas/net/Client.h", "type": "file", "title": "atlas/net/Client.h", "group": "Net", "covered": 4, "total": 19 },
    { "id": "api/Atlas.Net.Client", "type": "symbol", "title": "Atlas::Net::Client", "group": "Net", "covered": 3, "total": 10 }
  ],
  "edges": [[0, 2, "mentions"], [2, 1, "declared"]]
}
```

| Edge | From, to | Source |
| --- | --- | --- |
| `link` | doc to doc | Links of the graph |
| `mentions` | doc to symbol, symbol to doc | Links of the graph |
| `import` | file to file | `files[].imports[].path` |
| `declared` | symbol to file, C# symbol to namespace | `source.file` |

**Namespaces.** A C# `using` names a namespace, not a file. So C# files are not nodes of the includes view. A node of the type `namespace` (`ns:csharp:Atlas.Tools`) stands for the files whose top-level symbols are in it, and an `import` edge joins two namespaces. A `using` of a namespace that is not in the index gives no edge. C++ and Lua files, and files of plugins, use `files[].imports[].path`.

**The gate.** A `file` or `namespace` node exists only when it declares a symbol that this build shows, and it counts only such symbols. An edge needs both ends. A target without a node is not named, not even as text.

The types are in `src/depmap/mod.rs`, and `MapData::validate` checks these rules:

1. `type` is `doc`, `file`, `namespace` or `symbol`. Nodes sort by type in this order, then by id. Edges sort by their two numbers. Nothing repeats, and no edge joins a node with itself.
2. The id of a page is its node id. The others are `file:<path>` and `ns:<language>:<name>`.
3. No node has an address. The page of a `doc` or a `symbol` is its id, percent-encoded, plus `.html` (rule 1 of "Addresses"). A tile of a file or namespace opens the module page of its `group`.
4. `group` is the title of the navigation group for a document (the group that lists it, else the one it heads, else the one with its folder; empty when there is none), else the module, or `General` without one. The files of one namespace can be in several modules: the first by bytes counts.
5. `covered` and `total` count symbols as `docatlas coverage` does, with a note **or** a source comment. They stand together at symbols, files and namespaces, and never at a document. `total` is at least 1.
6. A C# type without a namespace belongs to `ns:csharp:` with the title `(global)`. A nested type belongs to the namespace of its outermost type.
7. A link from a symbol page to a symbol page gives no edge.
8. Without a symbol index there are only `link` and `mentions`, and no node has numbers.

`tests/fixtures/map-data.json` is an example with every type.

The map page has four views: documents, includes, documents and code, coverage. The first three draw a graph with SVG and plain JavaScript. The start positions come from the node order, not from a random number. Above 300 nodes, the view shows groups (modules, folders), and a click opens one. "All groups" goes back. Never more than 300 nodes or groups are drawn: a line names the number of the rest, and the filter finds them. The coverage view is a heat map: one tile for each file, grouped by module, with the size from `total` and the colour from `covered / total`, plus the number as text, so that colour is not the only sign. A tile shows the file name (the tooltip and the accessible name have the full path and the numbers), or the full name of a namespace, cut at the front when it is too long. The tile colours are pale in the light theme and dark in the dark theme, so that `text-primary` reads on every ratio; an override of `map-coverage-low` and `map-coverage-high` must keep that. Print uses the light tokens. A table with the same data stands below each view for keyboards, screen readers and browsers without JavaScript.

**Using the graph.** Each type has its own shape (circle, square, hexagon, triangle) and each edge its own dash, and a legend names them. Hover and focus show the neighbours and dim the rest. A drag moves a node and a click opens its page; a drag of the background pans, the wheel zooms around the pointer, and Reset restores the start. By keyboard: Tab goes through the nodes, which are links, arrow keys move the focused node, and with the focus on the map itself they pan. A name (above a node, below a group circle) shows only when no shape and no earlier name is in its place; a hidden name shows after a zoom in, or on hover or focus. All names are drawn above all shapes. The count of a group is hidden when it does not fit in its circle; the title and the label of the group still give it. `map.js` computes a layout only for a new view, group or filter; everything else changes attributes, because a new element would lose the focus and the pointer. The page gives the script the address before a module name (`data-module-prefix`) and the limit (`data-node-limit`).

Each page has a **related** panel at its end, above the previous and next links. It is plain HTML from the backlinks of documents, sorted by title without regard to case, then by id, with at most 20 entries and then the number of the rest. A guide is any page without a symbol (see the table of templates), so on a symbol page all document backlinks stand in one list "Guides that mention it", and on a document page they stand in "Linked from".

## Tests of the site

Golden files are in `tests/fixtures/site/`, only for the pages that a task names. Also: every internal link and anchor resolves, two builds are identical, no text starts a request to another host.
