# Sources

Every address was opened on 2026-12-31 and answered with status 200, except where the table says otherwise. "Year" is given only where the page or the project states it; living documents have the date of access.

| Title | Author or project | Year | Address | Idea taken |
| --- | --- | --- | --- | --- |
| RFC 2963: rustdoc JSON | Rust project | accessed 2026 | https://rust-lang.github.io/rfcs/2963-rustdoc-json.html | A documentation tool can publish its data and leave the HTML to others. |
| `rustdoc_types::Crate` | Rust project | accessed 2026 | https://docs.rs/rustdoc-types/latest/rustdoc_types/struct.Crate.html | One whole number, `format_version`, tells a reader if it can read the file. |
| scip.proto | Sourcegraph, SCIP | accessed 2026 | https://raw.githubusercontent.com/sourcegraph/scip/main/scip.proto | Symbols are readable strings. A method has a `disambiguator` that is a simple identifier, so parameter types do not fit. |
| LSIF specification 0.6.0 | Microsoft | accessed 2026 | https://microsoft.github.io/language-server-protocol/specifications/lsif/0.6.0/specification/ | Monikers link symbols between projects. The rest serves editor requests, so it was not used. |
| ctags-json-output(5) | Universal Ctags | accessed 2026 | https://docs.ctags.io/en/latest/man/ctags-json-output.5.html | The output names its own version (`JSON_OUTPUT_VERSION`), so that client tools can handle a change. |
| Queries | Tree-sitter | accessed 2026 | https://tree-sitter.github.io/tree-sitter/using-parsers/queries/index.html | Patterns over node types, an option for the extractors. |
| node-types.json (C++) | tree-sitter-cpp | accessed 2026 | https://raw.githubusercontent.com/tree-sitter/tree-sitter-cpp/master/src/node-types.json | `class_specifier`, `struct_specifier`, `enum_specifier`, `alias_declaration`, `concept_definition`, `friend_declaration`, `field_declaration`, `preproc_def`, `preproc_function_def`, `access_specifier`. |
| node-types.json (C#) | tree-sitter-c-sharp | accessed 2026 | https://raw.githubusercontent.com/tree-sitter/tree-sitter-c-sharp/master/src/node-types.json | `class_declaration`, `record_declaration`, `interface_declaration`, `property_declaration`, `event_field_declaration`, `file_scoped_namespace_declaration`. |
| node-types.json (Rust) | tree-sitter-rust | accessed 2026 | https://raw.githubusercontent.com/tree-sitter/tree-sitter-rust/master/src/node-types.json | `struct_item`, `enum_item`, `trait_item`, `impl_item`, `function_item`, `macro_definition`, `mod_item`, `doc_comment`. |
| node-types.json (TypeScript) | tree-sitter-typescript | accessed 2026 | https://raw.githubusercontent.com/tree-sitter/tree-sitter-typescript/master/typescript/src/node-types.json | `interface_declaration`, `type_alias_declaration`, `method_signature`, `abstract_class_declaration`. |
| node-types.json (Python) | tree-sitter-python | accessed 2026 | https://raw.githubusercontent.com/tree-sitter/tree-sitter-python/master/src/node-types.json | `class_definition`, `function_definition`, `decorated_definition`, `type_alias_statement`. |
| The C++ domain | Sphinx | accessed 2026 | https://www.sphinx-doc.org/en/master/usage/domains/cpp.html | A function name without its signature means all overloads: the function group page. |
| Preprocessors | mdBook | accessed 2026 | https://rust-lang.github.io/mdBook/for_developers/preprocessors.html | JSON on stdin and stdout, an exit code for "not supported", a version check. |
| Theme | mdBook | accessed 2026 | https://rust-lang.github.io/mdBook/format/theme/index.html | A folder with files that replace the built-in ones. |
| Versioning | Docusaurus | accessed 2026 | https://docusaurus.io/docs/versioning | `versions.json` lists the versions from newest to oldest. |
| Sidebar navigation | Astro Starlight | accessed 2026 | https://starlight.astro.build/guides/sidebar/ | Groups that are written by hand next to groups that come from a folder. |
| Configuring what content is indexed | Pagefind | accessed 2026 | https://pagefind.app/docs/indexing/ | Index only the main content of a page. |
| Setting up filters | Pagefind | accessed 2026 | https://pagefind.app/docs/filtering/ | A filter for each section of the site. |
| lunr.js | Oliver Nightingale | accessed 2026 | https://lunrjs.com/ | Inverted index with prefix search; needs one loaded corpus unless sharded by hand. |
| MiniSearch | Luca Orrù | accessed 2026 | https://lucaong.github.io/minisearch/ | Small client full-text search; same single-blob trade-off as lunr. |
| Pagefind search | Pagefind | accessed 2026 | https://pagefind.app/docs/search/ | WASM client and lazy chunks; rejected for the no-Node docatlas binary. |
| Features | The Cargo Book | accessed 2026 | https://doc.rust-lang.org/cargo/reference/features.html | `dep:` hides an optional crate behind a named feature. |
| `toml` | toml-rs | accessed 2026 | https://docs.rs/toml/latest/toml/ | The configuration reader. |
| `basic-toml` | David Tolnay | accessed 2026 | https://github.com/dtolnay/basic-toml | A reader for TOML 0.5, rejected in D8. |
| `pulldown-cmark` | pulldown-cmark | accessed 2026 | https://docs.rs/pulldown-cmark/latest/pulldown_cmark/ | Candidate for S1. |
| CommonMark 0.31.2 | John MacFarlane | 2024 | https://spec.commonmark.org/0.31.2/ | Which characters need an escape in a comment. A code fence ends only with the same character, at least as long (section 4.5). |
| `tree-sitter` 0.27.3 crate docs | Tree-sitter | accessed 2026 | https://docs.rs/tree-sitter/0.27.3/tree_sitter/ | `Parser`, `Query`, `QueryCursor`, `StreamingIterator` and `QueryMatch::captures()` API for the C++ extractor. |
| `tree-sitter-cpp` 0.23.4 crate docs | Tree-sitter | accessed 2026 | https://docs.rs/tree-sitter-cpp/0.23.4/tree_sitter_cpp/ | `tree_sitter_cpp::LANGUAGE` `LanguageFn` integration via `tree-sitter-language`. |
| Annotations | LuaLS | accessed 2026 | https://luals.github.io/wiki/annotations/ | `---@meta` marks a file that only describes, `---@param`, `---@return`, `---@class`, `---@field`, `---@deprecated`. |
| LDoc manual | LDoc | accessed 2026 | https://lunarmodules.github.io/ldoc/manual/manual.md.html | `---` starts a doc comment, `@param` and `@tparam` tags. |
| node-types.json (Lua) | tree-sitter-lua | accessed 2026 | https://raw.githubusercontent.com/tree-sitter-grammars/tree-sitter-lua/main/src/node-types.json | `function_declaration`, `assignment_statement`, `dot_index_expression`, `method_index_expression`, `bracket_index_expression`, `table_constructor`. |
| Recommended XML tags for C# | Microsoft | accessed 2026 | https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/xmldoc/recommended-tags | The tags that the C# rules turn into text. |
| How to write documentation | rustdoc | accessed 2026 | https://doc.rust-lang.org/rustdoc/how-to-write-documentation.html | Doc comments are markdown (later language). |
| TSDoc | Microsoft | accessed 2026 | https://tsdoc.org/ | Tags of doc comments (later language). |
| PEP 257 | Python | accessed 2026 | https://peps.python.org/pep-0257/ | A docstring is the first statement (later language). |
| d3-force | D3 | accessed 2026 | https://d3js.org/d3-force | The usual forces: link, charge, centre. The map writes its own small version with fixed start positions. |
| d3-zoom | D3 | accessed 2026 | https://d3js.org/d3-zoom | Zoom around the pointer: the point of the map below it stays there. |
| Understanding SC 2.5.7: Dragging Movements | W3C | accessed 2026 | https://www.w3.org/WAI/WCAG22/Understanding/dragging-movements.html | What a drag does needs another way too: arrow keys and buttons on the map. |
| WCAG 2.2 | W3C | accessed 2026 | https://www.w3.org/TR/WCAG22/ | Colour is not the only sign (1.4.1), so each type has a shape and each edge a dash. |
| `hidden` | MDN | accessed 2026 | https://developer.mozilla.org/en-us/docs/Web/html/reference/global_attributes/hidden | A `display` rule beats the attribute, so the style sheet needs its own `[hidden]` rule. |
| `tree-sitter-lua` 0.5.0 crate docs | tree-sitter-grammars | accessed 2026 | https://docs.rs/tree-sitter-lua/0.5.0/tree_sitter_lua/ | `tree_sitter_lua::LANGUAGE` and `NODE_TYPES` (`variable_declaration`, `function_definition`, `function_call`, `return_statement`, `parameters`, `vararg_expression`, `field`, `comment`) for the Lua extractor. |

Opened, but no idea taken yet: Doxygen [grouping](https://www.doxygen.nl/manual/grouping.html) and [customizing](https://www.doxygen.nl/manual/customize.html), Sphinx [autodoc](https://www.sphinx-doc.org/en/master/usage/extensions/autodoc.html), Starlight [overrides](https://starlight.astro.build/reference/overrides/).

## UNVERIFIED

These statements come from general knowledge. The task that depends on one checks it.

- Browsers block `fetch()` and ES modules for pages from `file://` (D7).
- GitHub Pages leaves out folders that start with `_` when `.nojekyll` is missing.
- Many static hosts serve `page.html` for the address `/page` (D6).
- The BM25 values k1 = 1.2 and b = 0.75 are the usual defaults ([site.md](site.md)).
- Pagefind loads its index with `fetch` and WebAssembly (D7).
