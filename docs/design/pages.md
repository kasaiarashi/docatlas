# Generated page format

`docatlas pages` writes one markdown file for each top-level symbol. `tests/fixtures/graph/api/` holds the page of every symbol of the fixture index: the page writer must reproduce these files from `tests/fixtures/symbols.json` (the notes come from the files themselves).

The machine owns everything except the text between `BEGIN HUMAN` and `END HUMAN` and the value `needs-review: false`.

## Example

````markdown
---
symbol: Atlas::Net::Client
kind: class
module: Net
header: atlas/net/Client.h
audience: public
hash: 5d41...
needs-review: true
---

# Atlas::Net::Client

<!-- BEGIN GENERATED: signature -->
```cpp
class Client : public Endpoint
```
<!-- END GENERATED: signature -->

<!-- BEGIN GENERATED: comment -->
A connection to one server.
<!-- END GENERATED: comment -->

<!-- BEGIN HUMAN: Atlas::Net::Client -->
One client owns one socket.
<!-- END HUMAN: Atlas::Net::Client -->

## Nested Types

<!-- BEGIN GENERATED: nested -->
- [`Stats`](Atlas.Net.Client.Stats.md)
<!-- END GENERATED: nested -->

## Members

<!-- BEGIN GENERATED: members -->
### Atlas::Net::Client::Send(const Packet&)

```cpp
bool Send(const Packet& packet);
```

Sends one packet.
<!-- END GENERATED: members -->

## Member Documentation

### Atlas::Net::Client::Send(const Packet&)

<!-- BEGIN HUMAN: Atlas::Net::Client::Send(const Packet&) -->
| Parameter | Description |
| --- | --- |
| `packet` | |
<!-- END HUMAN: Atlas::Net::Client::Send(const Packet&) -->

## Orphaned Symbols

### Atlas::Net::Client::Flush()

<!-- BEGIN HUMAN: Atlas::Net::Client::Flush() -->
Waits until the queue is empty.
<!-- END HUMAN: Atlas::Net::Client::Flush() -->
````

## Front matter

The seven keys above, in this order, for every language. No key is added for a language, a line number or a base type: the fence word gives the language, and the site reads other data from the symbol index.

| Key | Value |
| --- | --- |
| `symbol` | `qualified_name` |
| `kind` | `kind_label`, or `kind`. A `function_group` is `function`. |
| `module`, `header`, `audience` | From the symbol. `/` in paths. |
| `hash` | See below. |
| `needs-review` | `true` or `false` |

The graph takes the title from the first heading. A page has no `when`. `docatlas check` does not warn about a missing `when` or a missing inbound link on a node with the key `symbol`.

## File name

1. Replace `::` in the qualified name with `.`.
2. Replace each run of characters outside `A-Z a-z 0-9 _ .` with `-`, and remove `-` at both ends.
3. When step 2 changed nothing and no other qualified name of the index is equal without regard to case, the name is `<name>.md`.
4. Else it is `<name>-<first 8 hex digits of SHA-256(qualified name)>.md`: `Atlas.Result-void-d74c700e.md`.
5. When two languages have the same qualified name, both files get the hash of `<language>:<qualified name>`.

Compute the names from **all** symbols, before a filter, so that a filter never renames a page. A name above 200 bytes keeps its first 180 bytes and gets the hash.

All pages are in one flat folder. The module is not part of the path: a type that moves to another module keeps its id, its address and its notes.

## Layout

Exact text, with one empty line between parts. Parts in brackets are left out when they are empty.

1. Front matter, then `# <qualified name>`.
2. The `signature` block.
3. [The `comment` block.]
4. The human section of the symbol.
5. [`## Nested Types` and the `nested` block: `` - [`<name>`](<file name>) `` for each type with this `enclosing_type`, in index order.] A page of a level does not link to a nested type that is less public than the page itself.
6. [`## Members` and the `members` block.] Each member: `### <id>`, the fenced signature, [`` Header: `<header>` `` when it differs from the page], [the comment]. An empty line stands between these parts and between members.
7. [`## Member Documentation`: for each member `### <id>` and its human section.]
8. [`## Orphaned Symbols`: for each orphan `### <id>` and its human section.]

Details:

- A block is `<!-- BEGIN GENERATED: name -->\n<text>\n<!-- END GENERATED: name -->`.
- The signature block of a function group holds the different signatures of its members, one after the other.
- An empty human section has no line between its marks.
- Between part 7 and part 8 stands one empty line. Without part 6 and part 7, two empty lines stand before part 8. The file ends after the last mark with `\n`. A page without members and orphans ends with `\n\n`: the empty line after part 4 or part 5 stays.

## Hash

`hash` is the lower-case SHA-256 of the UTF-8 text

```text
<signature block>\n<comment block>\n<nested block>\n<members block>
```

A comment or nested block that the page does not have is an empty string, and its `\n` stays. The members block is always in the hash: without members it is the BEGIN mark, an empty text and the END mark (`...members -->\n\n<!-- END...`).

## needs-review

1. A new page: `true`. Nobody checked it.
2. The new hash differs from `hash` in the file: `true`.
3. Else the value of the file stays.

Only a person writes `false`.

## Human sections

Read the sections of the old file with `<!-- BEGIN HUMAN: id -->` to the `END HUMAN` mark with the same id. Sections below `## Orphaned Symbols` are the old orphans.

For the symbol itself: the section with its id, else empty.

For each member, in order:

1. A section with the same id: keep its text without a change (line ends at both ends are trimmed).
2. Else the first section, in file order, that starts with `<qualified_name>(`, that is not the id of a current member and that no other member took: the signature changed. **Migrate** it.
3. Else a stub: the parameter table with an empty description for each parameter that has a name. Without such a parameter: empty.

```markdown
| Parameter | Description |
| --- | --- |
| `slot` | |
```

**Migrate**: take the descriptions from the rows `` | `name` | text | ``. Remove all lines that start with `|`. Write the rest, an empty line, and a new table with a row for each current parameter: with the old description when the name is equal, else an empty stub row. Without parameters write only the rest.

**Orphans**: a section that no member took and that has text moves below `## Orphaned Symbols`. A section "has text" when it has a line outside a table, or a table row with a description. An empty stub is dropped. Old orphans stay, in their order, and new ones follow. When an orphan with the same id exists with other text, join both with an empty line.

An orphan does not go back by itself when its declaration returns. A person moves the text.

## Comment to markdown

`src/pages/` changes the plain comment into markdown that shows the text as written:

1. Lines of a paragraph join with a space. An empty line starts a new paragraph.
2. `-`, `*`, `•`, `1.`, `1)` and `a)` start a list item: after an empty line, at the start of the text, inside a list, with an indentation, when the line above ends with `:`, `.`, `;` or `)`, or when a later line of the paragraph is also an item. The mark becomes `-`, a number stays, a letter stays as text behind `-`. Deeper indentation nests.
3. Text that is indented by two or more columns after an empty line or after a line that ends with `:` becomes a fenced block with the word `text`. The fence is longer than any run of backticks in it.
4. `` `code` `` stays. A URL becomes `<url>`.
5. Elsewhere, escape with `\`: `<`, `[`, `` ` ``, `~`, `|` always. `*` except between white space. `_` except between letters or digits. `\` before punctuation. `&` when an entity follows. `#`, `>`, `-`, `+`, `=` and `1.` at the start of a paragraph.

## Runs

1. **A second run changes no file.** Write only when the text differs.
2. A file with `\r\n` keeps `\r\n`: compare and write with the line end of the file.
3. A page whose symbol is no longer in the index stays, with its notes. The command prints the number of these pages and their names. It does not delete them without `--prune`.
4. A markdown file in the folder without the key `symbol` is not touched.
5. `--audience <level>` writes only symbols and members of exactly this level. Use it only with a separate output folder: in the folder with the notes, the notes of the other members would become orphans. Without the option, all levels are written, and the site filters.
6. Output of the command: `<n> pages, <n> written, <n> need review, <n> without a symbol`.

`--prune` handles the pages whose symbol is gone. A generated page without human text is removed (parameter tables without a description are not text). A page with human text gets `orphan: true` in its front matter: the file stays, the sites leave it out, and coverage never counted it. The next run with the symbol back writes the page without the key. `--prune` does not work with `--audience`, nor with an index without symbols.

`docatlas generate --check` compares only the pages, because the index and the sites are build output that a clean checkout does not have.

## Coverage

`docatlas coverage` counts each top-level symbol and each member. A function group counts as one more symbol next to its overloads.

- *Documented*: the human section has text (as defined for orphans). The percentage and `--fail-on-undocumented` (exit 1) use this count.
- It also prints the number with a source comment, with a note, with one of them, and with none. A group has a comment when one of its overloads has one.
- `--by-module`: `module`, `symbols`, `comment`, `note`, `none` separated by tabs, with a head line.
- `--list-missing`: kind, id, header separated by tabs, for each symbol with neither.
- An empty index has 100.0 %.

## Traps for readers of a page

1. Each member id is a heading two times, so the second one has the slug `<slug>-2`. The first one (the declaration) is the address of the member. Overloads can also share a slug: `F(int*)` and `F(int&)` give `f-int` and `f-int-2`. Always take the slug from `Node::sections`, never compute it again.
2. A parameter type can contain `[[maybe_unused]]`. In a heading or a HUMAN mark the graph would read it as a wikilink. So the graph ignores links in headings and HTML comments of nodes with the key `symbol`.
3. A fence can have more than three backticks. `graph::Fence` follows them. Do not test for three backticks.
