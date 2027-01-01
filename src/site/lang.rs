//! Qualified names and display titles per source language. Contract: docs/design/symbol-index.md.

use crate::symbols::Symbol;

/// `::` for C++ and Rust; `.` for C#, TypeScript, Python, Lua and plugin languages.
pub fn qualified_separator(language: &str) -> &'static str {
    match language {
        "cpp" | "c++" | "rust" => "::",
        _ => ".",
    }
}

/// The segments of a qualified name (does not split inside generic arity markers).
pub fn qualified_parts<'a>(qualified_name: &'a str, language: &str) -> Vec<&'a str> {
    let sep = qualified_separator(language);
    if sep == "::" {
        qualified_name.split("::").collect()
    } else {
        qualified_name.split('.').collect()
    }
}

pub fn parent_qualified(qualified_name: &str, language: &str) -> Option<String> {
    let mut parts = qualified_parts(qualified_name, language);
    if parts.len() <= 1 {
        return None;
    }
    parts.pop();
    Some(parts.join(qualified_separator(language)))
}

pub fn short_name(qualified_name: &str, language: &str) -> String {
    qualified_parts(qualified_name, language)
        .last()
        .map(|s| (*s).to_string())
        .unwrap_or_else(|| qualified_name.to_string())
}

/// The scopes around a symbol, the nearest first.
pub fn scopes(qualified_name: &str, language: &str) -> Vec<String> {
    let mut parts = qualified_parts(qualified_name, language);
    let sep = qualified_separator(language);
    let mut out = Vec::new();
    while !parts.is_empty() {
        parts.pop();
        if !parts.is_empty() {
            out.push(parts.join(sep));
        }
    }
    out
}

/// The language tag on the first fenced code block in a signature section body.
pub fn signature_fence_lang(signature_md: &str) -> Option<String> {
    for line in signature_md.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            let lang = t.trim_start_matches('`').trim();
            return Some(if lang.is_empty() {
                "text".into()
            } else {
                lang.into()
            });
        }
    }
    None
}

/// C# namespace prefix of a type (everything before the last segment).
pub fn csharp_namespace(qualified_name: &str) -> String {
    let parts = qualified_parts(qualified_name, "csharp");
    if parts.len() <= 1 {
        return String::new();
    }
    parts[..parts.len() - 1].join(".")
}

/// Show ``Name`1`` as `Name<T>` when generic parameters are known.
pub fn format_csharp_generic_segment(name: &str, template_parameters: &[String]) -> String {
    let Some(idx) = name.rfind('`') else {
        return name.to_string();
    };
    if template_parameters.is_empty() {
        return name.to_string();
    }
    let base = &name[..idx];
    format!("{base}<{}>", template_parameters.join(", "))
}

pub fn display_qualified_name(sym: &Symbol) -> String {
    display_qualified_name_for(&sym.qualified_name, &sym.language, &sym.template_parameters)
}

pub fn display_qualified_name_for(
    qualified_name: &str,
    language: &str,
    template_parameters: &[String],
) -> String {
    if language != "csharp" || template_parameters.is_empty() {
        return qualified_name.to_string();
    }
    let sep = qualified_separator(language);
    let mut parts: Vec<String> = qualified_parts(qualified_name, language)
        .into_iter()
        .map(|s| s.to_string())
        .collect();
    if let Some(last) = parts.last_mut() {
        *last = format_csharp_generic_segment(last, template_parameters);
    }
    parts.join(sep)
}

/// When the index is missing, a lone `::` means C++; otherwise `.` languages need the index.
pub fn infer_language_from_qualified(qualified_name: &str) -> &'static str {
    if qualified_name.contains("::") {
        "cpp"
    } else {
        "csharp"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_follow_the_contract() {
        assert_eq!(qualified_separator("cpp"), "::");
        assert_eq!(qualified_separator("rust"), "::");
        assert_eq!(qualified_separator("csharp"), ".");
        assert_eq!(qualified_separator("lua"), ".");
        assert_eq!(qualified_separator("flow-graph"), ".");
    }

    #[test]
    fn csharp_parent_is_the_outer_type() {
        assert_eq!(
            parent_qualified("Atlas.Demo.PagedList`1", "csharp"),
            Some("Atlas.Demo".into())
        );
        assert_eq!(
            parent_qualified("Atlas::Net::Client", "cpp"),
            Some("Atlas::Net".into())
        );
    }

    #[test]
    fn scopes_respect_the_separator() {
        assert_eq!(scopes("door.open", "lua"), vec!["door".to_string()]);
        assert_eq!(
            scopes("A.B.C", "csharp"),
            vec!["A.B".to_string(), "A".to_string()]
        );
    }

    #[test]
    fn csharp_display_replaces_generic_arity() {
        let shown = display_qualified_name_for("Atlas.Demo.PagedList`1", "csharp", &["T".into()]);
        assert_eq!(shown, "Atlas.Demo.PagedList<T>");
    }
}
