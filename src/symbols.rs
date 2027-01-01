//! Symbol index types: the contract between extractors, the page writer and the site.
//! The format is described in docs/design/symbol-index.md. Change both together.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Raised only for a change that an older reader cannot ignore.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolIndex {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub generator: String,
    /// Every source file that was read, sorted by `path`.
    #[serde(default)]
    pub files: Vec<SourceFile>,
    /// Top-level symbols: one entry per language and qualified name.
    #[serde(default)]
    pub symbols: Vec<Symbol>,
    /// Declarations that an extractor could not read, sorted by file and line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub file: String,
    pub line: u32,
    /// The first line of the declaration.
    pub text: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    /// Path relative to the project folder, with `/`.
    pub path: String,
    pub language: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub module: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<Import>,
}

/// One `#include`, `import` or `use`: an edge of the dependency map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// The target as written in the source.
    pub target: String,
    /// `SourceFile::path` of the target, when the index holds that file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Class,
    Struct,
    Union,
    Enum,
    Interface,
    Trait,
    Module,
    /// All free functions with one qualified name. The overloads are its members.
    FunctionGroup,
    Function,
    Method,
    Field,
    Property,
    Event,
    Enumerator,
    Alias,
    Constant,
    Variable,
    Concept,
    Macro,
    /// A kind of an external extractor. `kind_label` names it.
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    Public,
    Protected,
    Internal,
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    /// Empty for a parameter without a name.
    #[serde(default)]
    pub name: String,
    /// The type without parameter names. `_` when the source declares no type.
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    /// `SourceFile::path`.
    pub file: String,
    /// The first line of the declaration, from 1.
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    /// Stable id: the qualified name, plus the parameter types for a function or method.
    pub id: String,
    pub kind: SymbolKind,
    /// The word that a page shows in place of `kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind_label: Option<String>,
    pub name: String,
    pub qualified_name: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub module: String,
    /// The file as a user names it: an include path, or a path relative to the source root.
    #[serde(default)]
    pub header: String,
    pub source: SourceLocation,
    pub signature: String,
    /// Plain text without comment marks. The page writer changes it to markdown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// A level name from `[audience] levels`.
    #[serde(default)]
    pub audience: String,
    #[serde(default)]
    pub access: Access,
    /// False for a forward declaration.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub is_definition: bool,
    /// The qualified name of the type around a nested type.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub enclosing_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub template_parameters: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<String>,
    /// Base types as written, without the access word.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bases: Vec<String>,
    /// The message of the deprecation, or an empty string when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<String>,
    /// Members in source order. A nested type is a top-level symbol, not a member.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Symbol>,
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

impl Symbol {
    /// An id stands in a heading and in an HTML comment of the page.
    pub fn has_valid_id(&self) -> bool {
        !self.id.is_empty() && !self.id.contains(['\n', '\r']) && !self.id.contains("-->")
    }
}

impl SymbolIndex {
    pub fn from_json(text: &str) -> Result<SymbolIndex, String> {
        let index: SymbolIndex =
            serde_json::from_str(text).map_err(|e| format!("symbol index: {e}"))?;
        index.validate()?;
        Ok(index)
    }

    /// Two-space JSON with `\n` and a final line end: equal input gives equal bytes.
    pub fn to_json(&self) -> Result<String, String> {
        let mut text =
            serde_json::to_string_pretty(self).map_err(|e| format!("symbol index: {e}"))?;
        text.push('\n');
        Ok(text)
    }

    /// Checks the rules that every reader relies on.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "symbol index: schema_version {} is not supported (this docatlas reads {SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        if !self.files.windows(2).all(|w| w[0].path < w[1].path) {
            return Err("symbol index: files are not sorted by path, or a path repeats".into());
        }
        let files: BTreeSet<&str> = self.files.iter().map(|f| f.path.as_str()).collect();
        let key = |s: &Symbol| (s.qualified_name.clone(), s.language.clone());
        if !self.symbols.windows(2).all(|w| key(&w[0]) < key(&w[1])) {
            return Err(
                "symbol index: symbols are not sorted by qualified name and language, or one repeats"
                    .into(),
            );
        }
        for symbol in &self.symbols {
            let mut ids = BTreeSet::new();
            for s in std::iter::once(symbol).chain(&symbol.members) {
                if !s.has_valid_id() {
                    return Err(format!("symbol index: invalid id {:?}", s.id));
                }
                if !ids.insert(&s.id) {
                    return Err(format!("symbol index: duplicate id {}", s.id));
                }
                if !files.contains(s.source.file.as_str()) {
                    return Err(format!(
                        "symbol index: {} names the unknown file {}",
                        s.id, s.source.file
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/symbols.json");

    #[test]
    fn fixture_round_trips_byte_for_byte() {
        let index = SymbolIndex::from_json(FIXTURE).unwrap();
        assert_eq!(index.to_json().unwrap(), FIXTURE);
    }

    #[test]
    fn fixture_covers_the_contract() {
        let index = SymbolIndex::from_json(FIXTURE).unwrap();
        let all: Vec<&Symbol> = index
            .symbols
            .iter()
            .flat_map(|s| std::iter::once(s).chain(&s.members))
            .collect();
        assert!(all.len() >= 40, "{} symbols", all.len());
        for kind in [
            SymbolKind::Class,
            SymbolKind::Enum,
            SymbolKind::Alias,
            SymbolKind::Macro,
            SymbolKind::FunctionGroup,
            SymbolKind::Method,
            SymbolKind::Field,
        ] {
            assert!(all.iter().any(|s| s.kind == kind), "no {kind:?}");
        }
        assert!(all.iter().any(|s| !s.enclosing_type.is_empty()));
        assert!(all.iter().any(|s| !s.template_parameters.is_empty()));
        assert!(all.iter().any(|s| s.deprecated.is_some()));
        let audiences: BTreeSet<&str> = all.iter().map(|s| s.audience.as_str()).collect();
        assert_eq!(
            audiences.into_iter().collect::<Vec<_>>(),
            ["internal", "public"]
        );
    }

    #[test]
    fn rejects_a_newer_schema_and_a_duplicate_symbol() {
        let mut index = SymbolIndex::from_json(FIXTURE).unwrap();
        index.symbols.insert(0, index.symbols[0].clone());
        assert!(index.validate().unwrap_err().contains("not sorted"));
        index.schema_version = SCHEMA_VERSION + 1;
        assert!(index.validate().unwrap_err().contains("not supported"));
    }
}
