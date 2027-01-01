//! Deterministic page file names for symbols.
//! Contract: docs/design/pages.md ("File name").

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::graph::Node;
use crate::symbols::{Symbol, SymbolIndex};

/// Maximum filename stem length (in bytes) before truncating and appending a hash.
const MAX_STEM_BYTES: usize = 200;
/// Kept prefix length (in bytes) when a stem exceeds `MAX_STEM_BYTES`.
const TRUNCATED_STEM_BYTES: usize = 180;

/// Lowercase SHA-256 hex digest of UTF-8 text.
pub fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Computes the file name of each top-level symbol from the full index before filtering.
pub struct FileNames {
    stem_collisions: BTreeSet<String>,
    multi_lang_stems: BTreeSet<String>,
}

impl FileNames {
    pub fn from_symbols(symbols: &[Symbol]) -> Self {
        let mut by_dotted_lower: BTreeMap<String, BTreeSet<(&str, &str)>> = BTreeMap::new();
        let mut langs_by_dotted_lower: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();

        for sym in symbols {
            let dotted_lower = sym.qualified_name.replace("::", ".").to_lowercase();
            by_dotted_lower
                .entry(dotted_lower.clone())
                .or_default()
                .insert((sym.language.as_str(), sym.qualified_name.as_str()));
            langs_by_dotted_lower
                .entry(dotted_lower)
                .or_default()
                .insert(sym.language.as_str());
        }

        let stem_collisions = by_dotted_lower
            .into_iter()
            .filter(|(_, entries)| entries.len() > 1)
            .map(|(lower, _)| lower)
            .collect();

        let multi_lang_stems = langs_by_dotted_lower
            .into_iter()
            .filter(|(_, langs)| langs.len() > 1)
            .map(|(lower, _)| lower)
            .collect();

        Self {
            stem_collisions,
            multi_lang_stems,
        }
    }

    pub fn file_name(&self, symbol: &Symbol) -> String {
        let name = symbol.qualified_name.replace("::", ".");
        let safe = sanitize(&name);
        let dotted_lower = name.to_lowercase();
        let is_multi_lang = self.multi_lang_stems.contains(&dotted_lower);
        let is_collision = self.stem_collisions.contains(&dotted_lower);
        let too_long = safe.len() > MAX_STEM_BYTES;

        if safe == name && !is_collision && !is_multi_lang && !too_long {
            format!("{name}.md")
        } else {
            let hash_input = if is_multi_lang {
                format!("{}:{}", symbol.language, symbol.qualified_name)
            } else {
                symbol.qualified_name.clone()
            };
            let hash = sha256_hex(&hash_input);
            let stem = if too_long {
                &safe[..TRUNCATED_STEM_BYTES]
            } else {
                &safe
            };
            format!("{stem}-{}.md", &hash[..8])
        }
    }
}

/// Finds the symbol of an API page. The key `symbol` is enough, except when two languages share the
/// name: then the file name decides.
#[derive(Default)]
pub struct PageSymbols {
    /// Qualified name to (position in `SymbolIndex::symbols`, file name without `.md`).
    by_name: HashMap<String, Vec<(usize, String)>>,
}

impl PageSymbols {
    pub fn new(index: &SymbolIndex) -> Self {
        let names = FileNames::from_symbols(&index.symbols);
        let mut by_name: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (i, s) in index.symbols.iter().enumerate() {
            let file = names.file_name(s);
            let stem = file.trim_end_matches(".md").to_string();
            by_name
                .entry(s.qualified_name.clone())
                .or_default()
                .push((i, stem));
        }
        Self { by_name }
    }

    /// The position of the symbol of `node` in `SymbolIndex::symbols`.
    pub fn of_page(&self, node: &Node) -> Option<usize> {
        let found = self.by_name.get(node.meta.get("symbol")?)?;
        if let [(only, _)] = found.as_slice() {
            return Some(*only);
        }
        let stem = node.id.rsplit('/').next().unwrap_or_default();
        found.iter().find(|(_, s)| s == stem).map(|(i, _)| *i)
    }

    /// The positions of the symbols with this qualified name, one for each language.
    pub fn named(&self, qualified_name: &str) -> impl Iterator<Item = usize> + '_ {
        self.by_name
            .get(qualified_name)
            .into_iter()
            .flatten()
            .map(|(i, _)| *i)
    }
}

/// Replaces each run of characters outside `A-Z a-z 0-9 _ .` with `-`, then trims `-` at both ends.
fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut in_bad_run = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
            out.push(ch);
            in_bad_run = false;
        } else if !in_bad_run {
            out.push('-');
            in_bad_run = true;
        }
    }
    out.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::{Access, SourceLocation, SymbolKind};

    fn make_sym(qname: &str, lang: &str) -> Symbol {
        Symbol {
            id: qname.into(),
            kind: SymbolKind::Class,
            kind_label: None,
            name: qname.rsplit("::").next().unwrap_or(qname).into(),
            qualified_name: qname.into(),
            language: lang.into(),
            module: "Core".into(),
            header: "a.h".into(),
            source: SourceLocation {
                file: "a.h".into(),
                line: 1,
            },
            signature: format!("class {qname}"),
            comment: String::new(),
            audience: "public".into(),
            access: Access::Public,
            is_definition: true,
            enclosing_type: String::new(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: None,
            bases: Vec::new(),
            deprecated: None,
            members: Vec::new(),
        }
    }

    #[test]
    fn simple_and_special_names_match_fixture() {
        let syms = vec![
            make_sym("Atlas::Net::Client", "cpp"),
            make_sym("Atlas::Result<void>", "cpp"),
            make_sym("Atlas::Math::operator+", "cpp"),
            make_sym("atlas_tools.packer.Packer", "python"),
        ];
        let names = FileNames::from_symbols(&syms);
        assert_eq!(names.file_name(&syms[0]), "Atlas.Net.Client.md");
        assert_eq!(names.file_name(&syms[1]), "Atlas.Result-void-d74c700e.md");
        assert_eq!(names.file_name(&syms[2]), "Atlas.Math.operator-0e2da59c.md");
        assert_eq!(names.file_name(&syms[3]), "atlas_tools.packer.Packer.md");
    }

    #[test]
    fn case_collision_hashes_both() {
        let syms = vec![make_sym("Atlas::Foo", "cpp"), make_sym("Atlas::foo", "cpp")];
        let names = FileNames::from_symbols(&syms);
        let a = names.file_name(&syms[0]);
        let b = names.file_name(&syms[1]);
        assert!(a.starts_with("Atlas.Foo-") && a.ends_with(".md"));
        assert!(b.starts_with("Atlas.foo-") && b.ends_with(".md"));
        assert_ne!(a.to_lowercase(), b.to_lowercase());
    }

    #[test]
    fn multi_language_collision_hashes_with_language_prefix() {
        let syms = vec![
            make_sym("Atlas.Client", "csharp"),
            make_sym("Atlas.Client", "typescript"),
        ];
        let names = FileNames::from_symbols(&syms);
        let cs = names.file_name(&syms[0]);
        let ts = names.file_name(&syms[1]);
        assert_eq!(
            cs,
            format!(
                "Atlas.Client-{}.md",
                &sha256_hex("csharp:Atlas.Client")[..8]
            )
        );
        assert_eq!(
            ts,
            format!(
                "Atlas.Client-{}.md",
                &sha256_hex("typescript:Atlas.Client")[..8]
            )
        );
        assert_ne!(cs, ts);
    }

    #[test]
    fn cross_separator_cpp_and_csharp_collision_hashes_both_with_language() {
        let syms = vec![
            make_sym("Atlas::Widget", "cpp"),
            make_sym("Atlas.Widget", "csharp"),
            make_sym("Atlas::UniqueCpp", "cpp"),
        ];
        let names = FileNames::from_symbols(&syms);
        let cpp = names.file_name(&syms[0]);
        let cs = names.file_name(&syms[1]);
        let unique = names.file_name(&syms[2]);

        assert_eq!(
            cpp,
            format!("Atlas.Widget-{}.md", &sha256_hex("cpp:Atlas::Widget")[..8])
        );
        assert_eq!(
            cs,
            format!(
                "Atlas.Widget-{}.md",
                &sha256_hex("csharp:Atlas.Widget")[..8]
            )
        );
        assert_ne!(cpp, cs);
        // Non-colliding C++ symbols keep their existing plain file name.
        assert_eq!(unique, "Atlas.UniqueCpp.md");
    }

    #[test]
    fn cross_separator_case_insensitive_collision_hashes_both() {
        let syms = vec![
            make_sym("Atlas::Widget", "cpp"),
            make_sym("Atlas.widget", "csharp"),
        ];
        let names = FileNames::from_symbols(&syms);
        let cpp = names.file_name(&syms[0]);
        let cs = names.file_name(&syms[1]);
        assert!(cpp.starts_with("Atlas.Widget-") && cpp.ends_with(".md"));
        assert!(cs.starts_with("Atlas.widget-") && cs.ends_with(".md"));
        assert_ne!(cpp.to_lowercase(), cs.to_lowercase());
    }

    #[test]
    fn long_name_truncates_to_180_bytes_plus_hash() {
        let long_qname = format!("A::{}", "x".repeat(210));
        let syms = vec![make_sym(&long_qname, "cpp")];
        let names = FileNames::from_symbols(&syms);
        let fname = names.file_name(&syms[0]);
        // 180 + '-' + 8 + ".md" = 192
        assert_eq!(fname.len(), 180 + 1 + 8 + 3);
        assert!(fname.starts_with(&format!("A.{}", "x".repeat(178))));
    }
}
