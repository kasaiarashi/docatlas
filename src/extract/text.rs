//! Text and syntax tree helpers that the built-in extractors share.

use crate::symbols::Access;
#[cfg(any(feature = "lang-cpp", feature = "lang-csharp"))]
use tree_sitter::Node;

/// The word of an access level in `[<language>] access`.
pub fn access_name(access: Access) -> &'static str {
    match access {
        Access::Public => "public",
        Access::Protected => "protected",
        Access::Internal => "internal",
        Access::Private => "private",
    }
}

/// Each run of white space becomes one space.
pub fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Collapses white space and removes the space before `[`, `,` and `)`. The space before `[[` stays
/// (stable id, rule 5).
pub fn normalize_type_spacing(s: &str) -> String {
    let collapsed = collapse_whitespace(s);
    let bytes = collapsed.as_bytes();
    let mut out = String::with_capacity(collapsed.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b' ' {
            let next = bytes.get(i + 1).copied();
            let next2 = bytes.get(i + 2).copied();
            let drop_space = match next {
                Some(b',') | Some(b')') => true,
                Some(b'[') => next2 != Some(b'['),
                _ => false,
            };
            if drop_space {
                i += 1;
                continue;
            }
        }
        let ch = collapsed[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.trim().to_string()
}

/// Joins a scope and a name with `.`.
#[cfg(any(feature = "lang-csharp", feature = "lang-lua"))]
pub fn qualify(scope: &str, name: &str) -> String {
    if scope.is_empty() {
        name.to_string()
    } else {
        format!("{scope}.{name}")
    }
}

/// A slice that moves both ends to the next character boundary outside it.
#[cfg(any(feature = "lang-csharp", feature = "lang-lua"))]
pub fn safe_slice(text: &str, start: usize, end: usize) -> &str {
    let mut s = start.min(text.len());
    let mut e = end.max(s).min(text.len());
    while s > 0 && !text.is_char_boundary(s) {
        s -= 1;
    }
    while e < text.len() && !text.is_char_boundary(e) {
        e += 1;
    }
    &text[s..e]
}

/// Removes a BOM and changes every line end to `\n`.
#[cfg(any(feature = "lang-csharp", feature = "lang-lua"))]
pub fn normalize_source(raw: &str) -> String {
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if stripped.contains('\r') {
        stripped.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        stripped.to_string()
    }
}

#[cfg(any(feature = "lang-cpp", feature = "lang-csharp"))]
pub fn find_named_child<'a, F>(node: Node<'a>, mut pred: F) -> Option<Node<'a>>
where
    F: FnMut(Node<'a>) -> bool,
{
    let mut cursor = node.walk();
    let found = node.named_children(&mut cursor).find(|&c| pred(c));
    found
}

#[cfg(any(feature = "lang-cpp", feature = "lang-csharp"))]
pub fn has_named_child<'a, F>(node: Node<'a>, pred: F) -> bool
where
    F: FnMut(Node<'a>) -> bool,
{
    find_named_child(node, pred).is_some()
}

/// Strips `^\s*\* ?` from a starred block comment continuation line.
#[cfg(any(feature = "lang-cpp", feature = "lang-csharp"))]
pub fn strip_starred_line(line: &str) -> &str {
    let t = line.trim_start();
    if let Some(after_star) = t.strip_prefix('*') {
        after_star.strip_prefix(' ').unwrap_or(after_star)
    } else {
        line
    }
}
