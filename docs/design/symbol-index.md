# Symbol index format

The symbol index is one JSON file. `src/symbols.rs` holds the types and `tests/fixtures/symbols.json` is an example with every feature. Schema version: **1**.

## Document

```json
{
  "schema_version": 1,
  "generator": "docatlas",
  "files": [
    {
      "path": "source/Net/include/atlas/net/Client.h",
      "language": "cpp",
      "module": "Net",
      "imports": [{ "target": "atlas/net/Packet.h", "path": "source/Net/include/atlas/net/Packet.h" }]
    }
  ],
  "symbols": []
}
```

| Key | Meaning |
| --- | --- |
| `schema_version` | A reader refuses another number. A new optional key does not change the number. A reader ignores unknown keys. |
| `generator` | `docatlas`. No program version, so that an update changes no index. |
| `files` | Every file that was read, also a file without symbols. `path` is relative to the project folder. |
| `files[].imports` | Each `#include`, `import` or `use` as written, without quotes or brackets. `path` is set when the target is a file of this index. It feeds the dependency map. |
| `symbols` | Top-level symbols, merged. |

`diagnostics` is present only when the C++ extractor could not read a declaration: `file`, `line`, `text`, `reason` and sometimes `hint`. Such a declaration is missing or can be wrong in `symbols`. The other extractors do not report yet.

## Symbol

| Key | Always | Meaning |
| --- | --- | --- |
| `id` | yes | Stable id. See below. |
| `kind` | yes | `class`, `struct`, `union`, `enum`, `interface`, `trait`, `module`, `function_group`, `function`, `method`, `field`, `property`, `event`, `enumerator`, `alias`, `constant`, `variable`, `concept`, `macro`, `other` |
| `kind_label` | | The word to show in place of `kind`, for example `flow graph`. |
| `name` | yes | The last part of the qualified name. |
| `qualified_name` | yes | With the separator of the language: `Atlas::Net::Client`, `atlas_tools.packer.Packer`. |
| `language` | yes | Lower case. It is also the word behind the code fence: `cpp`, `csharp`, `rust`, `typescript`, `python`, `lua`. |
| `module` | yes | The group of the symbol. Can be empty. |
| `header` | yes | The file as a user names it: relative to the source root (`atlas/net/Client.h`). |
| `source` | yes | `file` (a `files[].path`) and `line`, from 1: the first line of the declaration, also of its `template <...>` line. |
| `signature` | yes | The declaration without a body. Can have more than one line. |
| `comment` | | The doc comment as plain text without comment marks. |
| `audience` | yes | A level of `[audience] levels`. |
| `access` | yes | `public`, `protected`, `internal`, `private` |
| `is_definition` | | Present only when `false`: a forward declaration. |
| `enclosing_type` | | The qualified name of the type around a nested type. |
| `template_parameters` | | Template or generic parameters as written. |
| `parameters` | | `name` (can be empty), `type`, `default`. |
| `return_type` | | The type of the result, or the type of a field, constant or variable. |
| `bases` | | Base types as written, without the access word. |
| `deprecated` | | The message. An empty string when the mark has no message. |
| `members` | | Members in source order. |

"Always" keys are in every file that docatlas writes. An extractor can leave some out: [plugin-protocol.md](plugin-protocol.md) lists the values that docatlas fills in. A key without a value is left out, never `null`.

`line` changes when lines move. The page writer must not use it, or each edit of a header would change pages.

## Structure

1. A type, alias, constant, variable, concept or macro outside a type is a top-level symbol.
2. All free functions with one qualified name are one top-level `function_group`. Its `members` are the overloads with the kind `function`. The id of the group is the qualified name. `signature`, `header`, `module` and `source` come from the first overload. A group with one function is still a group. Its `comment` is empty.
3. Members have no members of their own. A type nested in a type is a top-level symbol with `enclosing_type`, and it is not in `members` of the outer type.
4. The members of a union without a name are members of the type around it.

## Stable id

The id is the key of the human notes, so a wrong id loses a note.

1. Function and method: `<qualified_name>(<types>)`. The types are joined with `, `. Without parameters: `()`.
2. Every other kind: `<qualified_name>`.
3. A parameter type has no parameter names, also not inside a function type: `const float[3]` for `const float position[3]`, `std::function<void(int)>` for `std::function<void(int index)>`.
4. The default value is not part of the type.
5. Runs of white space become one space. There is no space before `[`, `,` or `)`. Exception: the space before `[[` stays.
6. A C++ parameter list `(void)` is empty. C varargs give `...`. A pack is `Args&&...`.
7. A parameter without a declared type gives `_` (Python, Lua). Then the id does not depend on the parameter name.
8. The return type, `const`, `noexcept`, template parameters and default values are **not** in the id. Declarations with one id merge into one entry.
9. An operator keeps its source text: `Atlas::Math::operator+(const Vector3&, const Vector3&)`. A conversion operator has empty parentheses: `Atlas::Result::operator bool()`.
10. A specialisation keeps its arguments: `Atlas::Result<void>`.
11. An id stands on one line and does not contain `-->`.

Names per language, so that two files of one project do not collide:

| Language | Qualified name |
| --- | --- |
| C++ | `Namespace::Type::member` |
| C# | `Namespace.Type.Member`. A generic type has its arity: ``List`1`` |
| Rust | `crate::module::Type::method` |
| TypeScript | the module path with `.` for `/`, then the export: `net.client.Client` |
| Python | `package.module.Class.method` |
| Lua | `door.open` for a global of a `---@meta` file, else `Module.path.of.file.name`. See "Lua rules". |

## Merge

An extractor gives symbols per file. `src/index/` merges them. The result does not depend on the order of the files.

Symbols with the same `language` and `qualified_name` become one symbol:

1. Sort the declarations: definitions first, then more members first, then a declaration whose qualified name contains its module as a whole part (`::Module::`, `.Module.`), then `module`, `header`, `signature` by bytes.
2. The first one gives `kind`, `name`, `module`, `header`, `source`, `enclosing_type`, `parameters`, `return_type`, `bases`, `template_parameters` and `access`.
3. "Used" declarations have the same `is_definition` as the first one.
4. `signature`: for a type or a function group, the one of the first declaration. For another kind, the different signatures of the used declarations, joined with `\n`.
5. `comment`: the different non-empty comments of the used declarations, joined with an empty line. When none has a comment, use those of all declarations, because a class can have its comment above a forward declaration.
6. `audience`: the most public level of the used declarations.
7. `deprecated`: the first one that is set.
8. `members`: all members of the used declarations in this order. Members with one id merge: the first gives the values, signatures join with `\n`, comments join with an empty line, the most public audience wins. So `T& Value();` and `const T& Value() const;` share one entry.

A forward declaration without a definition in the index stays, with `is_definition: false`.

## Audience

The rule for one declaration, first match wins:

1. an override with `force = true` that matches the file,
2. a marker macro (`[audience.macros]`) between the start of the line of the declaration and its body,
3. the level of the enclosing type (for a member or a nested type),
4. a file marker (`[audience.file_macros]`) that stands alone on a line,
5. an override without `force`, then `audience` of the `[[source]]`, then `[audience] default`.

A function group has the most public level of its overloads.

## Order and determinism

1. `files` by `path`, `symbols` by `qualified_name` and then `language`. Compare bytes.
2. `members` keep source order. `imports` are sorted by `target` without repeats.
3. Keys have the order of the Rust structs. Two spaces of indentation, `\n`, one line end at the end of the file. Characters outside ASCII are not escaped.
4. `SymbolIndex::validate` checks the version, the order, unique ids per page and known files. Every reader calls it through `from_json`.
5. A second run gives identical bytes.

## C++ rules

The names in brackets are keys of `[cpp]` in [config.md](config.md).

**Before the parse**

1. Replace each call or use of a macro in `strip_macros`, `deprecated_macros` and `[audience]` with spaces of the same length, so that offsets stay correct. Keep the name in a `#define` line. Remove the macro and the white space behind it from a signature.
2. A value that an `#if` block selects (`kEnabled =`, then `#if` ... `#endif`) is replaced with spaces for the parser.
3. A macro with one parameter that the file defines and undefines again is expanded where a line calls it as a statement. Its declarations then have entries.

**Left out**

1. Private members and the types in a private part. `access` lists what stays.
2. Namespaces without a name and namespaces that match `exclude_namespaces`.
3. `friend class`, and a friend function without a body. A friend function with a body or `= default` is a member, whatever the access label says.
4. The definition of a member outside its class. Deduction guides, `using namespace`, `using enum`, `static_assert`.
5. Macros that do not match `public_macros`, that match `exclude_macros`, or that the file undefines again.
6. A declaration that a macro call makes, except rule 3 above.

**Signature**

1. The text from `template <...>` or `extern "C"` to the body. A function with a body ends with `;`. A type ends before `{`, on one line.
2. A value with a lambda, with an `#if`, or with `max_value_lines` or more line ends is left out: the declaration ends with `;` after the name.
3. A macro shows `#define NAME(parameters)` without its value.
4. `struct A { ... } a;` gives an entry for `A` and one for `a` with the signature `A a;`.
5. `float x, y, z;` has one entry with the first name.
6. The line breaks and the indentation inside a longer signature stay as in the source.

**Kinds**

A member variable is a `field`. Outside a type, `constexpr` or a `const` that is not a pointer gives `constant`, else `variable`. `using A::b;` is an `alias` with the name `b`.

**Conditions**

All branches of an `#if` are read. An access label inside an `#if` also applies after it.

**Comment of a declaration**

1. The comment that ends on the line above the declaration, or above its `template <...>` and attribute lines. Lines of `//` comments join. Two block comments do not join.
2. A comment behind the declaration on its last line, and the `//` lines below it that start four or more columns to the right of the declaration.
3. An empty line between comment and declaration separates them. When there is other code on the line before the declaration, there is no comment.
4. For a type with more than one line, the comment behind its last line is an end mark and is not used.
5. A macro without a comment takes the comment above the outermost `#if` around it.
6. Remove comment marks (`//`, `///`, `//!`, `/** */`, a left column of `*`), the common indentation, separator lines (`// -----`, `// ==== Title ====`) and lines that start with an entry of `comment_skip`. A tab counts as four columns.
7. A comment without a letter or digit is empty. When both rule 1 and rule 2 give text, an empty line joins them.

## C# rules

The names in brackets are keys of `[csharp]`.

1. **Symbols**: class, struct, record (`class` or `struct`, with `kind_label` `record`), interface, enum and delegate (`alias`, `kind_label` `delegate`) at the top level. Members: method, constructor (id `N.T.T(int)`), property, indexer (`N.T.this[int]`), event, field, constant, operator, enumerator. A finaliser and an explicit interface implementation are left out. The parameters of a primary constructor of a record are properties.
2. **Access** (`access`, default `public`, `protected`): `protected internal` counts as `protected`, `private protected` as `private`. Without a modifier: `internal` for a type, `private` for a member, `public` for a member of an interface or an enum. A type inside a type that is left out is left out too.
3. **Name**: a generic type has its arity (``List`1``). A generic method does not. The signature shows the parameters and the `where` lines.
4. **Id**: parameter types as written, with `ref`, `out`, `in` and `params`, without attributes, `this` and default values.
5. **Partial types** are one symbol. The merge joins `bases` of all parts, in the order of the merge, without repeats. The signature is the one of the first part.
6. **Comment**: XML to plain text. `<summary>` first, then `<remarks>`, `<returns>` as `Returns: ...`, `<param name="x">` and `<typeparam>` as a list `- x: ...`, `<exception>` as `Throws T: ...`, `<example>` and `<code>` as indented text. `<c>` gives `` `x` ``, `<see cref="T:N.Type"/>` and `<paramref name="x"/>` give the name in back quotes, `<para>` an empty line. Entities are decoded. Damaged XML gives its text without tags. `<inheritdoc/>` gives no comment. A `//` comment directly above counts only when there is no `///`.
7. **Attributes** are not in the signature. `[Obsolete("...")]` sets `deprecated`. An attribute whose name is in `[audience.macros]` marks the declaration.
8. **Imports**: each `using` namespace, also `global using` and `using static`, but not an alias. `path` stays empty, because a namespace is not a file. The map resolves it (see [site.md](site.md)).
9. All branches of an `#if` are read.

## Lua rules

Two styles must work: generated stubs with LuaLS annotations (`---@meta`, `---@class`, `---@param`, `---@return`), and scripts with plain `--` comments. LDoc tags (`@param`, `@tparam`, `@return`) after `---` are read too.

1. **Scope.** In a file with `---@meta`, a global has its own name: `door.open`. In every other file, the qualified name starts with the module of the source, if there is one, and the path of the file without `.lua`: `Shared.Ai.NpcMemory.get`. Reason: many scripts define a global `OnUpdate`, and one shared name would merge them into one symbol.
2. **The returned table.** `local M = {}` ... `return M` makes the file a `module` with the members of `M`, and the name `M` is not in any id. A file that returns nothing is a `module` with its global functions and tables. A table with `---@class` is a `class` with its functions and `---@field` lines, and the type after `:` is in `bases`. Its id comes from the table and not from the annotation, because the code uses the table. A `---@class` without a table (a shape) is a `class` with the annotated name.
3. **Members**: `function M.f()`, `M.f = function()`, `M["f"] = function()`, functions and fields in the table constructor, `function M:f()` as a `method`. Fields: `M.X = value` and `---@field`. A nested table is a field.
4. **Local functions** have the access `private` and are left out unless `[lua] access` lists it. `---@private`, `---@protected` and `---@package` (`internal`) set the access. The default is `public`, `protected`.
5. **Id**: types from `---@param`, else `_`, and `...` for varargs. A `:` method does not list `self`.
6. **Comment**: the block of `--`, `---` or `--[[ ]]` that ends on the line above. Annotation lines are not in it. Their text goes to the end: `- entity: ...`, `Returns: ...`. The comment at the top of a file belongs to the module, except lines of `[lua] comment_skip`.
7. **Deprecated**: `---@deprecated`. `---@overload` adds a line to the signature.
8. **Imports**: `require("x")`, `require 'x'` with one constant string. A computed name is ignored. `[lua.require_roots]` maps a prefix to a folder. Without a match, `a.b` is `a/b.lua` or `a/b/init.lua` below a source root.
