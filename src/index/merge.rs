//! Merges per-file extracted symbols and imports into a deterministic, validated `SymbolIndex`.
//! Rules: docs/design/symbol-index.md ("Merge", "Order and determinism").

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::extract::RawImport;
use crate::symbols::{Import, SourceFile, Symbol, SymbolIndex, SymbolKind, SCHEMA_VERSION};

/// Per-file metadata collected before cross-file import resolution and symbol merging.
#[derive(Debug, Clone)]
pub struct IndexedFile {
    pub path: String,
    pub header: String,
    pub language: String,
    pub module: String,
    pub imports: Vec<RawImport>,
}

/// Builds a merged, sorted, validated [`SymbolIndex`] from raw per-file outputs.
pub fn build_index(
    raw_files: Vec<IndexedFile>,
    raw_symbols: Vec<Symbol>,
    audience_levels: &[String],
    lua_require_roots: &BTreeMap<String, String>,
) -> Result<SymbolIndex, String> {
    let files = build_files(raw_files, lua_require_roots);
    let symbols = merge_symbols(raw_symbols, audience_levels);
    let index = SymbolIndex {
        schema_version: SCHEMA_VERSION,
        generator: "docatlas".to_string(),
        files,
        symbols,
        diagnostics: Vec::new(),
    };
    index.validate()?;
    Ok(index)
}

fn build_files(
    raw_files: Vec<IndexedFile>,
    lua_require_roots: &BTreeMap<String, String>,
) -> Vec<SourceFile> {
    // Deduplicate and sort by path.
    let mut by_path: BTreeMap<String, IndexedFile> = BTreeMap::new();
    for f in raw_files {
        by_path.entry(f.path.clone()).or_insert(f);
    }

    // Lookup tables for resolving `#include` / `import` targets to `SourceFile::path`.
    let mut by_header: HashMap<&str, &str> = HashMap::new();
    let mut by_module_header: HashMap<(&str, &str), &str> = HashMap::new();
    for f in by_path.values() {
        by_header
            .entry(f.header.as_str())
            .or_insert(f.path.as_str());
        if !f.module.is_empty() {
            by_module_header
                .entry((f.module.as_str(), f.header.as_str()))
                .or_insert(f.path.as_str());
        }
    }

    let mut out = Vec::with_capacity(by_path.len());
    for f in by_path.values() {
        let mut resolved: BTreeMap<String, Option<String>> = BTreeMap::new();
        for imp in &f.imports {
            let path = resolve_import(
                f,
                imp,
                &by_path,
                &by_header,
                &by_module_header,
                lua_require_roots,
            );
            let entry = resolved.entry(imp.target.clone()).or_insert(None);
            if entry.is_none() && path.is_some() {
                *entry = path;
            }
        }
        let imports = resolved
            .into_iter()
            .map(|(target, path)| Import { target, path })
            .collect();
        out.push(SourceFile {
            path: f.path.clone(),
            language: f.language.clone(),
            module: f.module.clone(),
            imports,
        });
    }
    out
}

fn resolve_import(
    file: &IndexedFile,
    imp: &RawImport,
    by_path: &BTreeMap<String, IndexedFile>,
    by_header: &HashMap<&str, &str>,
    by_module_header: &HashMap<(&str, &str), &str>,
    lua_require_roots: &BTreeMap<String, String>,
) -> Option<String> {
    // C# `using` directives name namespaces rather than files; `path` stays empty (C# rule 8).
    if file.language == "csharp" {
        return None;
    }
    if file.language == "lua" {
        return resolve_lua_import(
            file,
            &imp.target,
            by_path,
            by_header,
            by_module_header,
            lua_require_roots,
        );
    }
    if !imp.is_system {
        // Quoted include: check relative to the current file's directory first.
        if let Some(rel) = join_relative_dir(&file.path, &imp.target) {
            if by_path.contains_key(&rel) {
                return Some(rel);
            }
        }
    }
    if !file.module.is_empty() {
        if let Some(&p) = by_module_header.get(&(file.module.as_str(), imp.target.as_str())) {
            return Some(p.to_string());
        }
    }
    if let Some(&p) = by_header.get(imp.target.as_str()) {
        return Some(p.to_string());
    }
    if by_path.contains_key(&imp.target) {
        return Some(imp.target.clone());
    }
    None
}

fn resolve_lua_import(
    file: &IndexedFile,
    target: &str,
    by_path: &BTreeMap<String, IndexedFile>,
    by_header: &HashMap<&str, &str>,
    by_module_header: &HashMap<(&str, &str), &str>,
    lua_require_roots: &BTreeMap<String, String>,
) -> Option<String> {
    // 1. `[lua.require_roots]` prefix mapping: longest matching prefix wins.
    let best_prefix = lua_require_roots
        .iter()
        .filter(|(prefix, _)| !prefix.is_empty() && target.starts_with(prefix.as_str()))
        .max_by_key(|(prefix, _)| prefix.len());

    if let Some((prefix, folder_tpl)) = best_prefix {
        let folder = folder_tpl
            .replace("{module}", &file.module)
            .replace('\\', "/");
        let rest = &target[prefix.len()..];
        let rest_norm = rest.replace('\\', "/");
        let exact = join_and_normalize(&folder, &rest_norm);
        if by_path.contains_key(&exact) {
            return Some(exact);
        }
        if !rest_norm.ends_with(".lua") {
            let slashed = rest_norm.trim_start_matches('/').replace('.', "/");
            let file_cand = join_and_normalize(&folder, &format!("{slashed}.lua"));
            if by_path.contains_key(&file_cand) {
                return Some(file_cand);
            }
            let init_cand = join_and_normalize(&folder, &format!("{slashed}/init.lua"));
            if by_path.contains_key(&init_cand) {
                return Some(init_cand);
            }
        }
        return None;
    }

    // 2. Without a prefix match: `a.b` -> `a/b.lua` or `a/b/init.lua` below a source root.
    let norm = target.replace('\\', "/");
    let clean = norm.trim_start_matches('/');
    let candidates: Vec<String> = if clean.ends_with(".lua") {
        vec![normalize_rel_path(clean)]
    } else {
        let slashed = clean.replace('.', "/");
        vec![
            normalize_rel_path(&format!("{slashed}.lua")),
            normalize_rel_path(&format!("{slashed}/init.lua")),
        ]
    };

    for cand in candidates {
        if cand.is_empty() {
            continue;
        }
        if !file.module.is_empty() {
            if let Some(&p) = by_module_header.get(&(file.module.as_str(), cand.as_str())) {
                return Some(p.to_string());
            }
        }
        if let Some(&p) = by_header.get(cand.as_str()) {
            return Some(p.to_string());
        }
        if by_path.contains_key(&cand) {
            return Some(cand);
        }
    }

    None
}

fn join_and_normalize(folder: &str, rest: &str) -> String {
    let f = folder.trim_matches('/');
    let r = rest.trim_start_matches('/');
    if f.is_empty() {
        normalize_rel_path(r)
    } else if r.is_empty() {
        normalize_rel_path(f)
    } else {
        normalize_rel_path(&format!("{f}/{r}"))
    }
}

fn normalize_rel_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn join_relative_dir(file_path: &str, target: &str) -> Option<String> {
    let dir = match file_path.rfind('/') {
        Some(pos) => &file_path[..pos],
        None => "",
    };
    let mut parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn merge_symbols(raw: Vec<Symbol>, audience_levels: &[String]) -> Vec<Symbol> {
    let normalized = group_free_functions(raw, audience_levels);
    let mut groups: BTreeMap<(String, String), Vec<Symbol>> = BTreeMap::new();
    for sym in normalized {
        groups
            .entry((sym.qualified_name.clone(), sym.language.clone()))
            .or_default()
            .push(sym);
    }

    groups
        .into_values()
        .map(|decls| merge_same(decls, audience_levels))
        .collect()
}

/// Wraps top-level free functions (as emitted by plugins) into `FunctionGroup` symbols per file.
/// Cross-file overloads with the same `(qualified_name, language)` are then merged by `merge_same`.
fn group_free_functions(raw: Vec<Symbol>, audience_levels: &[String]) -> Vec<Symbol> {
    let mut out = Vec::with_capacity(raw.len());
    let mut by_file: BTreeMap<(String, String, String), Vec<Symbol>> = BTreeMap::new();

    for sym in raw {
        if sym.kind == SymbolKind::Function {
            by_file
                .entry((
                    sym.qualified_name.clone(),
                    sym.language.clone(),
                    sym.source.file.clone(),
                ))
                .or_default()
                .push(sym);
        } else {
            out.push(sym);
        }
    }

    for ((qname, language, _file), mut funcs) in by_file {
        funcs.sort_by(|a, b| {
            a.source
                .line
                .cmp(&b.source.line)
                .then_with(|| a.id.as_bytes().cmp(b.id.as_bytes()))
                .then_with(|| a.signature.as_bytes().cmp(b.signature.as_bytes()))
        });
        let refs: Vec<&Symbol> = funcs.iter().collect();
        let audience = most_public_audience(&refs, audience_levels, &funcs[0].audience);
        let first = &funcs[0];
        out.push(Symbol {
            id: qname.clone(),
            kind: SymbolKind::FunctionGroup,
            kind_label: first.kind_label.clone(),
            name: first.name.clone(),
            qualified_name: qname,
            language,
            module: first.module.clone(),
            header: first.header.clone(),
            source: first.source.clone(),
            signature: first.signature.clone(),
            comment: String::new(),
            audience,
            access: first.access,
            is_definition: true,
            enclosing_type: first.enclosing_type.clone(),
            template_parameters: Vec::new(),
            parameters: Vec::new(),
            return_type: None,
            bases: Vec::new(),
            deprecated: None,
            members: funcs,
        });
    }

    out
}

fn merge_same(mut declarations: Vec<Symbol>, audience_levels: &[String]) -> Symbol {
    declarations.sort_by(|a, b| {
        b.is_definition
            .cmp(&a.is_definition)
            .then_with(|| b.members.len().cmp(&a.members.len()))
            .then_with(|| {
                contains_module_part(&b.qualified_name, &b.module)
                    .cmp(&contains_module_part(&a.qualified_name, &a.module))
            })
            .then_with(|| a.module.as_bytes().cmp(b.module.as_bytes()))
            .then_with(|| a.header.as_bytes().cmp(b.header.as_bytes()))
            .then_with(|| a.signature.as_bytes().cmp(b.signature.as_bytes()))
            .then_with(|| a.source.file.as_bytes().cmp(b.source.file.as_bytes()))
            .then_with(|| a.source.line.cmp(&b.source.line))
    });

    let first_is_def = declarations[0].is_definition;
    let used: Vec<&Symbol> = declarations
        .iter()
        .filter(|s| s.is_definition == first_is_def)
        .collect();

    let first = used[0];
    let has_used_comment = used.iter().any(|s| !s.comment.is_empty());
    let commented: Vec<&Symbol> = if has_used_comment {
        used.clone()
    } else {
        declarations.iter().collect()
    };

    let is_single_sig = matches!(
        first.kind,
        SymbolKind::Class
            | SymbolKind::Struct
            | SymbolKind::Union
            | SymbolKind::Enum
            | SymbolKind::Interface
            | SymbolKind::Trait
            | SymbolKind::Module
            | SymbolKind::FunctionGroup
    );
    let signature = if is_single_sig {
        first.signature.clone()
    } else {
        join_distinct_signatures(&used)
    };

    // Group members by stable id in source order.
    let mut member_order: Vec<String> = Vec::new();
    let mut member_groups: HashMap<String, Vec<&Symbol>> = HashMap::new();
    for decl in &used {
        for member in &decl.members {
            if member.id == first.id {
                continue;
            }
            if !member_groups.contains_key(&member.id) {
                member_order.push(member.id.clone());
            }
            member_groups
                .entry(member.id.clone())
                .or_default()
                .push(member);
        }
    }

    let members: Vec<Symbol> = member_order
        .into_iter()
        .filter_map(|id| member_groups.remove(&id))
        .map(|group| merge_member(&group, audience_levels))
        .collect();

    let bases = join_distinct_bases(&used);
    combine(
        first,
        &used,
        &commented,
        signature,
        bases,
        members,
        audience_levels,
    )
}

fn merge_member(members: &[&Symbol], audience_levels: &[String]) -> Symbol {
    if members.len() == 1 {
        return members[0].clone();
    }
    let signature = join_distinct_signatures(members);
    combine(
        members[0],
        members,
        members,
        signature,
        members[0].bases.clone(),
        members[0].members.clone(),
        audience_levels,
    )
}

fn combine(
    first: &Symbol,
    declarations: &[&Symbol],
    commented: &[&Symbol],
    signature: String,
    bases: Vec<String>,
    members: Vec<Symbol>,
    audience_levels: &[String],
) -> Symbol {
    let comment = join_distinct_comments(commented);
    let audience = most_public_audience(declarations, audience_levels, &first.audience);
    let deprecated = declarations.iter().find_map(|s| s.deprecated.clone());

    Symbol {
        id: first.id.clone(),
        kind: first.kind,
        kind_label: first.kind_label.clone(),
        name: first.name.clone(),
        qualified_name: first.qualified_name.clone(),
        language: first.language.clone(),
        module: first.module.clone(),
        header: first.header.clone(),
        source: first.source.clone(),
        signature,
        comment,
        audience,
        access: first.access,
        is_definition: first.is_definition,
        enclosing_type: first.enclosing_type.clone(),
        template_parameters: first.template_parameters.clone(),
        parameters: first.parameters.clone(),
        return_type: first.return_type.clone(),
        bases,
        deprecated,
        members,
    }
}

fn join_distinct_bases(decls: &[&Symbol]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut bases = Vec::new();
    for d in decls {
        for b in &d.bases {
            if seen.insert(b.as_str()) {
                bases.push(b.clone());
            }
        }
    }
    bases
}

fn contains_module_part(qualified_name: &str, module: &str) -> bool {
    if module.is_empty() {
        return false;
    }
    let cpp_wrapped = format!("::{qualified_name}");
    if cpp_wrapped.contains(&format!("::{module}::")) {
        return true;
    }
    let dot_wrapped = format!(".{qualified_name}");
    dot_wrapped.contains(&format!(".{module}."))
}

fn join_distinct_signatures(decls: &[&Symbol]) -> String {
    let mut seen = BTreeSet::new();
    let mut parts = Vec::new();
    for d in decls {
        if seen.insert(d.signature.as_str()) {
            parts.push(d.signature.as_str());
        }
    }
    parts.join("\n")
}

fn join_distinct_comments(decls: &[&Symbol]) -> String {
    let mut seen = BTreeSet::new();
    let mut parts = Vec::new();
    for d in decls {
        if !d.comment.is_empty() && seen.insert(d.comment.as_str()) {
            parts.push(d.comment.as_str());
        }
    }
    parts.join("\n\n")
}

fn most_public_audience(decls: &[&Symbol], levels: &[String], fallback: &str) -> String {
    let rank = |lvl: &str| levels.iter().position(|l| l == lvl).unwrap_or(usize::MAX);
    decls
        .iter()
        .map(|s| s.audience.as_str())
        .min_by_key(|lvl| rank(lvl))
        .unwrap_or(fallback)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::{Access, SourceLocation};

    fn dummy_symbol(qname: &str, kind: SymbolKind) -> Symbol {
        Symbol {
            id: qname.into(),
            kind,
            kind_label: None,
            name: qname.rsplit("::").next().unwrap_or(qname).into(),
            qualified_name: qname.into(),
            language: "cpp".into(),
            module: "Core".into(),
            header: "core/Foo.h".into(),
            source: SourceLocation {
                file: "core/Foo.h".into(),
                line: 1,
            },
            signature: format!("class {qname}"),
            comment: String::new(),
            audience: "internal".into(),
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
    fn definition_replaces_forward_decl_and_inherits_forward_comment() {
        let mut fwd = dummy_symbol("Ns::Foo", SymbolKind::Class);
        fwd.is_definition = false;
        fwd.comment = "Documented on forward decl.".into();

        let mut def = dummy_symbol("Ns::Foo", SymbolKind::Class);
        def.is_definition = true;
        def.audience = "public".into();

        let files = vec![IndexedFile {
            path: "core/Foo.h".into(),
            header: "core/Foo.h".into(),
            language: "cpp".into(),
            module: "Core".into(),
            imports: Vec::new(),
        }];
        let levels = vec!["public".into(), "internal".into()];
        let idx = build_index(files, vec![fwd, def], &levels, &BTreeMap::new()).unwrap();
        assert_eq!(idx.symbols.len(), 1);
        assert!(idx.symbols[0].is_definition);
        assert_eq!(idx.symbols[0].comment, "Documented on forward decl.");
        assert_eq!(idx.symbols[0].audience, "public");
    }

    #[test]
    fn merges_const_and_non_const_member_overloads() {
        let mut cls = dummy_symbol("Ns::Box", SymbolKind::Class);
        let mut m1 = dummy_symbol("Ns::Box::Value", SymbolKind::Method);
        m1.id = "Ns::Box::Value()".into();
        m1.signature = "T& Value();".into();
        m1.comment = "Gets the value.".into();

        let mut m2 = dummy_symbol("Ns::Box::Value", SymbolKind::Method);
        m2.id = "Ns::Box::Value()".into();
        m2.signature = "const T& Value() const;".into();
        m2.audience = "public".into();

        cls.members = vec![m1, m2];
        let files = vec![IndexedFile {
            path: "core/Foo.h".into(),
            header: "core/Foo.h".into(),
            language: "cpp".into(),
            module: "Core".into(),
            imports: Vec::new(),
        }];
        let levels = vec!["public".into(), "internal".into()];
        let idx = build_index(files, vec![cls], &levels, &BTreeMap::new()).unwrap();
        assert_eq!(idx.symbols[0].members.len(), 1);
        let m = &idx.symbols[0].members[0];
        assert_eq!(m.signature, "T& Value();\nconst T& Value() const;");
        assert_eq!(m.comment, "Gets the value.");
        assert_eq!(m.audience, "public");
    }

    #[test]
    fn partial_type_merge_joins_bases_and_is_order_independent() {
        let mut part_a = dummy_symbol("Acme.Pipe", SymbolKind::Class);
        part_a.language = "csharp".into();
        part_a.header = "PipeA.cs".into();
        part_a.source.file = "src/PipeA.cs".into();
        part_a.signature = "public partial class Pipe : Base, IDisposable".into();
        part_a.bases = vec!["Base".into(), "IDisposable".into()];
        let mut m1 = dummy_symbol("Acme.Pipe.Run", SymbolKind::Method);
        m1.language = "csharp".into();
        m1.id = "Acme.Pipe.Run()".into();
        m1.source.file = "src/PipeA.cs".into();
        part_a.members = vec![m1];

        let mut part_b = dummy_symbol("Acme.Pipe", SymbolKind::Class);
        part_b.language = "csharp".into();
        part_b.header = "PipeB.cs".into();
        part_b.source.file = "src/PipeB.cs".into();
        part_b.signature = "public partial class Pipe : IDisposable, IRunnable".into();
        part_b.bases = vec!["IDisposable".into(), "IRunnable".into()];

        let file_a = IndexedFile {
            path: "src/PipeA.cs".into(),
            header: "PipeA.cs".into(),
            language: "csharp".into(),
            module: "Core".into(),
            imports: vec![RawImport {
                target: "System".into(),
                is_system: false,
            }],
        };
        let file_b = IndexedFile {
            path: "src/PipeB.cs".into(),
            header: "PipeB.cs".into(),
            language: "csharp".into(),
            module: "Core".into(),
            imports: Vec::new(),
        };
        let levels = vec!["public".into(), "internal".into()];

        let idx1 = build_index(
            vec![file_a.clone(), file_b.clone()],
            vec![part_a.clone(), part_b.clone()],
            &levels,
            &BTreeMap::new(),
        )
        .unwrap();
        let idx2 = build_index(
            vec![file_b, file_a],
            vec![part_b, part_a],
            &levels,
            &BTreeMap::new(),
        )
        .unwrap();

        assert_eq!(idx1.to_json().unwrap(), idx2.to_json().unwrap());
        assert_eq!(idx1.symbols.len(), 1);
        assert_eq!(idx1.symbols[0].bases, ["Base", "IDisposable", "IRunnable"]);
        assert_eq!(
            idx1.symbols[0].signature,
            "public partial class Pipe : Base, IDisposable"
        );
        assert_eq!(idx1.files[0].imports[0].path, None);
    }

    #[test]
    fn resolves_lua_requires_by_prefix_dots_and_init_lua() {
        let mut roots = BTreeMap::new();
        roots.insert("/Shared/".into(), "Games/Shared/Content/".into());
        roots.insert("/Game/".into(), "Games/{module}/Content/".into());
        roots.insert("/Game/Special/".into(), "Extras/".into());

        let files = vec![
            IndexedFile {
                path: "Games/Arena/Content/Scripts/Main.lua".into(),
                header: "Main.lua".into(),
                language: "lua".into(),
                module: "Arena".into(),
                imports: vec![
                    RawImport {
                        target: "/Shared/Scripts/Ai/Memory.lua".into(),
                        is_system: false,
                    },
                    RawImport {
                        target: "/Game/Scripts/Hero.lua".into(),
                        is_system: false,
                    },
                    RawImport {
                        target: "/Game/Special/helper".into(),
                        is_system: false,
                    },
                    RawImport {
                        target: "util.math".into(),
                        is_system: false,
                    },
                    RawImport {
                        target: "net".into(),
                        is_system: false,
                    },
                    RawImport {
                        target: "missing.mod".into(),
                        is_system: false,
                    },
                ],
            },
            IndexedFile {
                path: "Games/Shared/Content/Scripts/Ai/Memory.lua".into(),
                header: "Ai/Memory.lua".into(),
                language: "lua".into(),
                module: "Shared".into(),
                imports: Vec::new(),
            },
            IndexedFile {
                path: "Games/Arena/Content/Scripts/Hero.lua".into(),
                header: "Hero.lua".into(),
                language: "lua".into(),
                module: "Arena".into(),
                imports: Vec::new(),
            },
            IndexedFile {
                path: "Extras/helper.lua".into(),
                header: "helper.lua".into(),
                language: "lua".into(),
                module: "Extras".into(),
                imports: Vec::new(),
            },
            IndexedFile {
                path: "Games/Arena/Content/Scripts/util/math.lua".into(),
                header: "util/math.lua".into(),
                language: "lua".into(),
                module: "Arena".into(),
                imports: Vec::new(),
            },
            IndexedFile {
                path: "Games/Arena/Content/Scripts/net/init.lua".into(),
                header: "net/init.lua".into(),
                language: "lua".into(),
                module: "Arena".into(),
                imports: Vec::new(),
            },
        ];

        let levels = vec!["public".into(), "internal".into()];
        let idx = build_index(files, Vec::new(), &levels, &roots).unwrap();
        let main = idx
            .files
            .iter()
            .find(|f| f.path == "Games/Arena/Content/Scripts/Main.lua")
            .unwrap();
        let by_target: BTreeMap<&str, Option<&str>> = main
            .imports
            .iter()
            .map(|i| (i.target.as_str(), i.path.as_deref()))
            .collect();
        assert_eq!(
            by_target["/Shared/Scripts/Ai/Memory.lua"],
            Some("Games/Shared/Content/Scripts/Ai/Memory.lua")
        );
        assert_eq!(
            by_target["/Game/Scripts/Hero.lua"],
            Some("Games/Arena/Content/Scripts/Hero.lua")
        );
        assert_eq!(by_target["/Game/Special/helper"], Some("Extras/helper.lua"));
        assert_eq!(
            by_target["util.math"],
            Some("Games/Arena/Content/Scripts/util/math.lua")
        );
        assert_eq!(
            by_target["net"],
            Some("Games/Arena/Content/Scripts/net/init.lua")
        );
        assert_eq!(by_target["missing.mod"], None);
    }

    #[test]
    fn groups_top_level_plugin_functions_into_function_groups() {
        let mut f1 = dummy_symbol("door.open", SymbolKind::Function);
        f1.id = "door.open(_)".into();
        f1.language = "demo".into();
        f1.header = "door.demo".into();
        f1.source = SourceLocation {
            file: "scripts/door.demo".into(),
            line: 10,
        };
        f1.signature = "fn door.open(actor)".into();
        f1.comment = "Opens at default speed.".into();
        f1.audience = "internal".into();

        let mut f2 = dummy_symbol("door.open", SymbolKind::Function);
        f2.id = "door.open(_, _)".into();
        f2.language = "demo".into();
        f2.header = "door.demo".into();
        f2.source = SourceLocation {
            file: "scripts/door.demo".into(),
            line: 20,
        };
        f2.signature = "fn door.open(actor, speed)".into();
        f2.comment = "Opens at a given speed.".into();
        f2.audience = "public".into();

        let mut f3 = dummy_symbol("door.close", SymbolKind::Function);
        f3.id = "door.close()".into();
        f3.language = "demo".into();
        f3.header = "door.demo".into();
        f3.source = SourceLocation {
            file: "scripts/door.demo".into(),
            line: 30,
        };
        f3.signature = "fn door.close()".into();
        f3.comment = "Closes the door.".into();
        f3.audience = "public".into();

        let files = vec![IndexedFile {
            path: "scripts/door.demo".into(),
            header: "door.demo".into(),
            language: "demo".into(),
            module: "Core".into(),
            imports: Vec::new(),
        }];
        let levels = vec!["public".into(), "internal".into()];

        let idx1 = build_index(
            files.clone(),
            vec![f1.clone(), f2.clone(), f3.clone()],
            &levels,
            &BTreeMap::new(),
        )
        .unwrap();
        let idx2 = build_index(files, vec![f3, f2, f1], &levels, &BTreeMap::new()).unwrap();

        assert_eq!(idx1.to_json().unwrap(), idx2.to_json().unwrap());
        assert_eq!(idx1.symbols.len(), 2);

        let close = &idx1.symbols[0];
        assert_eq!(close.kind, SymbolKind::FunctionGroup);
        assert_eq!(close.id, "door.close");
        assert!(close.comment.is_empty());
        assert_eq!(close.members.len(), 1);
        assert_eq!(close.members[0].id, "door.close()");

        let open = &idx1.symbols[1];
        assert_eq!(open.kind, SymbolKind::FunctionGroup);
        assert_eq!(open.id, "door.open");
        assert_eq!(open.signature, "fn door.open(actor)");
        assert!(open.comment.is_empty());
        assert_eq!(open.audience, "public");
        assert_eq!(open.members.len(), 2);
        assert_eq!(open.members[0].id, "door.open(_)");
        assert_eq!(open.members[1].id, "door.open(_, _)");
    }
}
