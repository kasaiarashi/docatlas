# Dependencies

docatlas is one small binary. A crate needs a reason, a permissive licence (MIT, Apache-2.0, BSD, ISC, MPL) and a line here. No GPL or AGPL.

## Size of the release binary

`cargo build --release` on Windows x64, rustc 1.100.0.

| Date | Change | Bytes |
| --- | --- | ---: |
| 2026-12-31 | Baseline (1.1.1) | 3,212,800 |
| 2026-12-31 | M0 skeleton, config and index types not used yet | 3,273,216 |
| 2026-12-31 | M0 skeleton with both parsers in use (temporary build) | 4,024,320 |
| 2026-12-31 | S1: `pulldown-cmark` 0.13 (`html` only) for site markdown | 4,451,840 |
| 2026-12-31 | S2: build-time search index + `assets/search.js` (no new crates) | 4,578,304 |
| 2026-12-31 | S3: API page layout (`src/site/api.rs`, no new crates) | 4,826,624 |
| 2026-12-31 | X1 C++ extractor (`--no-default-features`, without `lang-cpp`) | 4,054,528 |
| 2026-12-31 | X1 C++ extractor (default features, with `lang-cpp`) | 9,253,888 |
| 2026-12-31 | Both lanes merged (T1) | 10,388,480 |
| 2026-12-31 | INT1: `generate`, audience gate (no new crates) | 10,497,536 |
| 2026-12-31 | X4: C# extractor (`tree-sitter-c-sharp` 0.25.1, default features `lang-cpp` + `lang-csharp`) | 16,458,752 |
| 2026-12-31 | X5: Lua extractor (`tree-sitter-lua` 0.5.0, default features `lang-cpp` + `lang-csharp` + `lang-lua`) | 16,807,936 |
| 2026-12-31 | INT2: M4 joined (no new crates), all languages, the default | 17,050,112 |
| 2026-12-31 | INT2: only `lang-cpp` and `lang-lua` | 11,186,176 |
| 2026-12-31 | INT2: `--no-default-features` | 5,721,600 |

The code for the next release, `cargo build --release` on macOS arm64 (Apple M2 Pro), 2026-12-31. The files differ from the Windows ones above, so compare only inside one table:

| Build | Bytes |
| --- | ---: |
| 1.1.1 | 2,456,736 |
| `--no-default-features` | 4,525,712 |
| `--no-default-features --features lang-cpp` | 9,368,624 |
| All languages, the default | 15,313,712 (3.68 MB packed with gzip) |

In the first table, the third row is the true cost of `serde`, `toml` and the types with their derived code (about 0.8 MB), because the linker removes unused code from the second.

## Crates of this job

| Crate | Licence | Reason | Alternatives |
| --- | --- | --- | --- |
| `serde` 1 (derive) | MIT or Apache-2.0 | Typed reading and writing of the symbol index and the config, with errors that name the line and the key. `serde_json` already uses its core. | Reading `serde_json::Value` by hand: more code, and no error for a wrong key. |
| `toml` 1 (`parse`, `serde`, `std` only) | MIT or Apache-2.0 | Reads `docatlas.toml`. Maintained, TOML 1.x. Without the features for writing. | `basic-toml`: TOML 0.5, and the same build was larger (4,095,488 bytes). JSON: no comments. |
| `pulldown-cmark` 0.13 (`html` only, default features off) | MIT | CommonMark to HTML for `docatlas build` (tables, tasks, footnotes). | Hand-rolling: more code and edge cases. |
| `tree-sitter` 0.27.3 (optional, features `lang-cpp`, `lang-csharp`, `lang-lua`) | MIT | Incremental parser runtime and query engine for built-in source extractors. | Hand-written parsers: fragile on templates, attributes and preprocessor branches. |
| `tree-sitter-cpp` 0.23.4 (optional, feature `lang-cpp`) | MIT | C++ grammar behind `lang-cpp` (default on). Adds ~5.2 MB to release binary for C parse tables; `--no-default-features` omits it. | libclang: external LLVM runtime dependency. |
| `tree-sitter-c-sharp` 0.25.1 (optional, feature `lang-csharp`) | MIT | C# grammar behind `lang-csharp` (default on). Adds ~5.7 MB to release binary for C parse tables; `--no-default-features` omits it. | Roslyn: external .NET runtime dependency. |
| `tree-sitter-lua` 0.5.0 (optional, feature `lang-lua`) | MIT | Lua grammar behind `lang-lua` (default on). Adds ~0.33 MB total with extractor (~0.05 MB grammar tables); `--no-default-features` omits it. | External Lua plugin requiring a Lua interpreter on PATH. |

## Licence check

`cargo metadata --all-features` on 2026-12-31: no crate has only a GPL, LGPL or AGPL licence. One crate for UEFI systems (`r-efi`) offers LGPL as a third choice next to MIT and Apache-2.0. The other licences are MIT, Apache-2.0, BSD, 0BSD, ISC, Zlib, Unicode-3.0, Unlicense or MIT, and CDLA-Permissive-2.0 (the root certificates).

## Candidates

The versions and licences are from crates.io on 2026-12-31. The lane that adds a crate moves its line to the table above and adds the size.

| Crate | Version | Licence | For | Advice |
| --- | --- | --- | --- | --- |
| `tree-sitter-rust` | 0.24.2 | MIT | later | Feature `lang-rust`. |
| `tree-sitter-typescript` | 0.23.2 | MIT | later | Feature `lang-typescript`. |
| `tree-sitter-python` | 0.25.0 | MIT | later | Feature `lang-python`. |
| `pulldown-cmark` | 0.13.6 | MIT | S1 | `default-features = false`, feature `html`. |
| `regex` | 1.13.2 | MIT or Apache-2.0 | X1, X2 | Write small scanners by hand first. It has no look-around, which some patterns need. |
| `globset` | 0.4.22 | MIT (or Unlicense) | X1 | A hand-written matcher for `*`, `**` and `?` is about 40 lines. Prefer it. |
| `minijinja` | 3.1.0 | Apache-2.0 | S1 | Not needed: the templates need no engine. |

The grammars compile C code. `cargo install` needed a C compiler before them too, because `ureq` uses `ring` for TLS. The README says it. `sha2` is already a dependency, so page hashes need no crate.

## Cargo features

```toml
[features]
default = ["lang-cpp", "lang-csharp", "lang-lua"]
lang-cpp = ["dep:tree-sitter", "dep:tree-sitter-cpp"]
lang-csharp = ["dep:tree-sitter", "dep:tree-sitter-c-sharp"]
lang-lua = ["dep:tree-sitter", "dep:tree-sitter-lua"]
```

A build without a feature still accepts the language name and says which feature is missing.
