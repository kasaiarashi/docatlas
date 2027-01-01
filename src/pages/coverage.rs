//! Documentation coverage reporting for a symbol index and its generated pages.
//! Contract: docs/design/pages.md ("Coverage").

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::pages::names::FileNames;
use crate::pages::writer::{
    is_documented, kind_name, normalize_for_parse, parse_human_sections, split_orphaned_section,
    OrderedSections,
};
use crate::symbols::{Symbol, SymbolIndex, SymbolKind};

/// Maximum number of undocumented symbols listed in the default summary.
const MAX_LISTED_UNDOCUMENTED: usize = 25;

#[derive(Debug)]
pub struct CoverageEntry<'a> {
    pub symbol: &'a Symbol,
    pub has_comment: bool,
    pub has_note: bool,
    pub has_text: bool,
}

/// The human notes of a generated page, without the orphaned ones.
pub fn page_notes(raw: &str) -> OrderedSections {
    let norm = normalize_for_parse(raw);
    let (main, _) = split_orphaned_section(&norm);
    parse_human_sections(main)
}

/// What one page counts: its symbol and each member that `shown` keeps. `docatlas coverage` and the
/// dependency map both count with this function.
pub fn count_symbol<'a>(
    top: &'a Symbol,
    shown: impl Fn(&Symbol) -> bool,
    notes: &OrderedSections,
) -> Vec<CoverageEntry<'a>> {
    let members: Vec<&Symbol> = top.members.iter().filter(|m| shown(m)).collect();
    let has_note = |s: &Symbol| notes.get(&s.id).is_some_and(is_documented);
    let entry = |symbol: &'a Symbol, overloads: &[&Symbol]| {
        let note = has_note(symbol);
        let comment = !symbol.comment.is_empty() || overloads.iter().any(|m| !m.comment.is_empty());
        CoverageEntry {
            symbol,
            has_comment: comment,
            has_note: note,
            has_text: comment || note || overloads.iter().any(|m| has_note(m)),
        }
    };
    let overloads: &[&Symbol] = if top.kind == SymbolKind::FunctionGroup {
        &members
    } else {
        &[]
    };
    std::iter::once(entry(top, overloads))
        .chain(members.iter().map(|m| entry(m, &[])))
        .collect()
}

#[derive(Debug, Default)]
pub struct CoverageReport<'a> {
    pub entries: Vec<CoverageEntry<'a>>,
    pub total_symbols: usize,
    pub documented_symbols: usize,
    pub undocumented_symbols: Vec<&'a str>,
}

impl<'a> CoverageReport<'a> {
    pub fn coverage_percentage(&self) -> f64 {
        if self.total_symbols > 0 {
            (self.documented_symbols as f64) * 100.0 / (self.total_symbols as f64)
        } else {
            100.0
        }
    }

    pub fn evaluate(
        index: &'a SymbolIndex,
        pages_dir: &Path,
        target_audience: Option<&str>,
        modules: &[String],
    ) -> Result<Self, String> {
        if !modules.is_empty() {
            let unknown: Vec<&str> = modules
                .iter()
                .filter(|m| {
                    !index
                        .symbols
                        .iter()
                        .any(|s| s.module.eq_ignore_ascii_case(m))
                })
                .map(String::as_str)
                .collect();
            if !unknown.is_empty() {
                return Err(format!("no symbols in module(s): {}", unknown.join(", ")));
            }
        }

        let mut report = CoverageReport::default();
        let file_names = FileNames::from_symbols(&index.symbols);
        let mut cache: BTreeMap<String, OrderedSections> = BTreeMap::new();

        for top in &index.symbols {
            if !modules.is_empty() && !modules.iter().any(|m| m.eq_ignore_ascii_case(&top.module)) {
                continue;
            }
            if let Some(target) = target_audience {
                if top.audience != target {
                    continue;
                }
            }

            let file_name = file_names.file_name(top);
            if !cache.contains_key(&file_name) {
                let path = pages_dir.join(&file_name);
                let sections = if path.is_file() {
                    let raw = fs::read_to_string(&path)
                        .map_err(|e| format!("read {}: {e}", path.display()))?;
                    page_notes(&raw)
                } else {
                    OrderedSections::default()
                };
                cache.insert(file_name.clone(), sections);
            }

            let shown = |m: &Symbol| target_audience.is_none_or(|t| m.audience == t);
            for entry in count_symbol(top, shown, &cache[&file_name]) {
                report.add(entry);
            }
        }

        Ok(report)
    }

    fn add(&mut self, entry: CoverageEntry<'a>) {
        self.total_symbols += 1;
        if entry.has_note {
            self.documented_symbols += 1;
        } else {
            self.undocumented_symbols.push(&entry.symbol.id);
        }
        self.entries.push(entry);
    }

    pub fn format_summary(&self, list_undocumented: bool) -> String {
        let mut out = String::new();
        let with_comment = self.entries.iter().filter(|e| e.has_comment).count();
        let with_note = self.entries.iter().filter(|e| e.has_note).count();
        let with_either = self.entries.iter().filter(|e| e.has_text).count();
        let with_none = self.entries.iter().filter(|e| !e.has_text).count();

        let _ = writeln!(
            out,
            "Documentation coverage: {:.1}% ({} of {} symbols documented)",
            self.coverage_percentage(),
            self.documented_symbols,
            self.total_symbols
        );
        let _ = writeln!(out, "  With a source comment: {with_comment}");
        let _ = writeln!(out, "  With a human note: {with_note}");
        let _ = writeln!(out, "  With a comment or a note: {with_either}");
        let _ = writeln!(out, "  With none: {with_none}");

        if list_undocumented && !self.undocumented_symbols.is_empty() {
            let _ = writeln!(
                out,
                "Undocumented symbols ({}):",
                self.undocumented_symbols.len()
            );
            for sym in self
                .undocumented_symbols
                .iter()
                .take(MAX_LISTED_UNDOCUMENTED)
            {
                let _ = writeln!(out, "  - {sym}");
            }
            if self.undocumented_symbols.len() > MAX_LISTED_UNDOCUMENTED {
                let _ = writeln!(
                    out,
                    "  ... and {} more",
                    self.undocumented_symbols.len() - MAX_LISTED_UNDOCUMENTED
                );
            }
        }
        out
    }

    pub fn format_by_module(&self) -> String {
        let mut by_mod: BTreeMap<&str, (usize, usize, usize, usize)> = BTreeMap::new();
        for e in &self.entries {
            let counts = by_mod
                .entry(e.symbol.module.as_str())
                .or_insert((0, 0, 0, 0));
            counts.0 += 1;
            if e.has_comment {
                counts.1 += 1;
            }
            if e.has_note {
                counts.2 += 1;
            }
            if !e.has_text {
                counts.3 += 1;
            }
        }

        let mut out = String::from("module\tsymbols\tcomment\tnote\tnone\n");
        for (module, (total, comment, note, none)) in by_mod {
            let _ = writeln!(out, "{module}\t{total}\t{comment}\t{note}\t{none}");
        }
        out
    }

    pub fn format_missing(&self) -> String {
        let mut out = String::new();
        for e in self.entries.iter().filter(|e| !e.has_text) {
            let header = e.symbol.header.replace('\\', "/");
            let _ = writeln!(out, "{}\t{}\t{header}", kind_name(e.symbol), e.symbol.id);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::SCHEMA_VERSION;

    #[test]
    fn empty_index_has_100_percent_coverage() {
        let idx = SymbolIndex {
            diagnostics: Vec::new(),
            schema_version: SCHEMA_VERSION,
            generator: "docatlas".into(),
            files: Vec::new(),
            symbols: Vec::new(),
        };
        let report = CoverageReport::evaluate(&idx, Path::new("."), None, &[]).unwrap();
        assert_eq!(report.total_symbols, 0);
        assert_eq!(report.documented_symbols, 0);
        assert!((report.coverage_percentage() - 100.0).abs() < f64::EPSILON);
        assert!(report.undocumented_symbols.is_empty());
        assert!(report
            .format_summary(true)
            .contains("100.0% (0 of 0 symbols documented)"));
    }
}
