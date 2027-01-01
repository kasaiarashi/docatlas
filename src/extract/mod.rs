//! Built-in extractors, one file per language, each behind a cargo feature (`lang-cpp`, ...).
//! An extractor turns one source file into unmerged symbols. `index` merges and sorts them.
//! Contract: docs/design/symbol-index.md. Owner: lane `extract`.

#[cfg(feature = "lang-cpp")]
pub mod cpp;
#[cfg(feature = "lang-cpp")]
mod cpp_comments;
#[cfg(feature = "lang-cpp")]
mod cpp_preprocess;
#[cfg(feature = "lang-csharp")]
pub mod csharp;
#[cfg(feature = "lang-lua")]
pub mod lua;
pub mod pattern;
#[cfg(any(feature = "lang-cpp", feature = "lang-csharp", feature = "lang-lua"))]
mod text;
#[cfg(feature = "lang-csharp")]
pub mod xml_doc;

use crate::config::Config;
use crate::symbols::{Diagnostic, Symbol};

/// One `#include`, `import` or `use` discovered in a source file before path resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawImport {
    pub target: String,
    pub is_system: bool,
}

/// Output of extracting a single source file before merging across files.
#[derive(Debug, Default)]
pub struct ExtractResult {
    pub symbols: Vec<Symbol>,
    pub imports: Vec<RawImport>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Inputs passed to a language extractor for one source file.
#[cfg_attr(
    not(any(feature = "lang-cpp", feature = "lang-csharp", feature = "lang-lua")),
    allow(dead_code)
)]
pub struct FileContext<'a> {
    pub text: &'a str,
    /// Path relative to the project folder (becomes `SourceFile::path`).
    pub file_path: &'a str,
    /// User-facing include/header path relative to the resolved source root.
    pub header: &'a str,
    pub module: &'a str,
    /// Default audience for declarations without a marker (after non-force overrides).
    pub default_audience: &'a str,
    /// Forced audience from an override with `force = true` (beats declaration markers).
    pub forced_audience: Option<&'a str>,
    pub config: &'a Config,
}
