//! Build-time syntax highlighting with a small scanner (no extra crate).

const CPP_KW: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "auto",
    "bitand",
    "bitor",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "char8_t",
    "char16_t",
    "char32_t",
    "class",
    "compl",
    "concept",
    "const",
    "consteval",
    "constexpr",
    "constinit",
    "const_cast",
    "continue",
    "co_await",
    "co_return",
    "co_yield",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "operator",
    "or",
    "or_eq",
    "private",
    "protected",
    "public",
    "register",
    "reinterpret_cast",
    "requires",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar_t",
    "while",
    "xor",
    "xor_eq",
];

const CSHARP_KW: &[&str] = &[
    "abstract",
    "as",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "false",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "goto",
    "if",
    "implicit",
    "in",
    "int",
    "interface",
    "internal",
    "is",
    "lock",
    "long",
    "nameof",
    "namespace",
    "new",
    "null",
    "object",
    "operator",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "record",
    "ref",
    "return",
    "sbyte",
    "sealed",
    "short",
    "sizeof",
    "stackalloc",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unsafe",
    "ushort",
    "using",
    "var",
    "virtual",
    "void",
    "volatile",
    "when",
    "where",
    "while",
    "yield",
];

const LUA_KW: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

pub fn highlight_html(lang: &str, code: &str) -> String {
    match lang {
        "cpp" | "c++" | "c" | "h" | "hpp" => highlight_with_rules(code, &CppRules),
        "csharp" | "cs" => highlight_with_rules(code, &CsharpRules),
        "lua" => highlight_with_rules(code, &LuaRules),
        _ => escape_only(code),
    }
}

fn escape_only(code: &str) -> String {
    let mut out = String::new();
    for c in code.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

trait HighlightRules {
    fn keywords(&self) -> &'static [&'static str];
    fn line_comment(&self, bytes: &[u8], i: usize) -> Option<usize>;
    fn block_comment(&self, code: &str, i: usize) -> Option<usize>;
    fn string_end(&self, code: &str, bytes: &[u8], i: usize) -> Option<usize>;
    fn preprocessor(&self, bytes: &[u8], i: usize) -> Option<usize>;
    fn type_name(&self, word: &str) -> bool;
}

struct CppRules;
struct CsharpRules;
struct LuaRules;

impl HighlightRules for CppRules {
    fn keywords(&self) -> &'static [&'static str] {
        CPP_KW
    }
    fn line_comment(&self, bytes: &[u8], i: usize) -> Option<usize> {
        (bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'/')).then(|| i + 2)
    }
    fn block_comment(&self, code: &str, i: usize) -> Option<usize> {
        code[i..]
            .starts_with("/*")
            .then(|| code[i + 2..].find("*/").map_or(code.len(), |p| i + p + 4))
    }
    fn string_end(&self, _code: &str, bytes: &[u8], i: usize) -> Option<usize> {
        let c = bytes[i];
        if c == b'"' || c == b'\'' {
            Some(scan_quoted(bytes, i + 1, c))
        } else {
            None
        }
    }
    fn preprocessor(&self, bytes: &[u8], i: usize) -> Option<usize> {
        (bytes[i] == b'#' && (i == 0 || bytes[i - 1] == b'\n')).then(|| i + 1)
    }
    fn type_name(&self, word: &str) -> bool {
        word.chars()
            .next()
            .map(|c| c.is_ascii_uppercase())
            .unwrap_or(false)
    }
}

impl HighlightRules for CsharpRules {
    fn keywords(&self) -> &'static [&'static str] {
        CSHARP_KW
    }
    fn line_comment(&self, bytes: &[u8], i: usize) -> Option<usize> {
        (bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'/')).then(|| i + 2)
    }
    fn block_comment(&self, code: &str, i: usize) -> Option<usize> {
        code[i..]
            .starts_with("/*")
            .then(|| code[i + 2..].find("*/").map_or(code.len(), |p| i + p + 4))
    }
    fn string_end(&self, code: &str, bytes: &[u8], i: usize) -> Option<usize> {
        if bytes[i] == b'@' && bytes.get(i + 1) == Some(&b'"') {
            return Some(scan_csharp_verbatim(code, bytes, i));
        }
        if code[i..].starts_with("$\"\"\"\"") || code[i..].starts_with("\"\"\"") {
            return Some(scan_csharp_raw_string(code, i));
        }
        if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'"') {
            return Some(scan_csharp_interpolated(bytes, i));
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            return Some(scan_quoted(bytes, i + 1, bytes[i]));
        }
        None
    }
    fn preprocessor(&self, bytes: &[u8], i: usize) -> Option<usize> {
        (bytes[i] == b'#' && (i == 0 || bytes[i - 1] == b'\n')).then(|| i + 1)
    }
    fn type_name(&self, word: &str) -> bool {
        word.chars()
            .next()
            .map(|c| c.is_ascii_uppercase())
            .unwrap_or(false)
    }
}

impl HighlightRules for LuaRules {
    fn keywords(&self) -> &'static [&'static str] {
        LUA_KW
    }
    fn line_comment(&self, bytes: &[u8], i: usize) -> Option<usize> {
        if bytes.get(i) == Some(&b'-') && bytes.get(i + 1) == Some(&b'-') {
            if bytes.get(i + 2) == Some(&b'[') {
                return None;
            }
            return Some(i + 2);
        }
        None
    }
    fn block_comment(&self, code: &str, i: usize) -> Option<usize> {
        if !code.get(i..).is_some_and(|s| s.starts_with("--[")) {
            return None;
        }
        let after = &code[i + 3..];
        if let Some(rest) = after.strip_prefix('[') {
            if let Some(close) = rest.find("]]") {
                return Some(i + 3 + 1 + close + 2);
            }
            return Some(code.len());
        }
        scan_lua_long_bracket(code, i + 2)
    }
    fn string_end(&self, _code: &str, bytes: &[u8], i: usize) -> Option<usize> {
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            return Some(scan_quoted(bytes, i + 1, bytes[i]));
        }
        if bytes[i] == b'[' {
            return scan_lua_long_bracket(_code, i);
        }
        None
    }
    fn preprocessor(&self, _bytes: &[u8], _i: usize) -> Option<usize> {
        None
    }
    fn type_name(&self, _word: &str) -> bool {
        false
    }
}

fn scan_quoted(bytes: &[u8], mut i: usize, quote: u8) -> usize {
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return (i + 1).min(bytes.len());
        }
        i += 1;
    }
    bytes.len()
}

fn scan_csharp_verbatim(_code: &str, bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if bytes.get(i + 1) == Some(&b'"') {
                i += 2;
                continue;
            }
            return (i + 1).min(bytes.len());
        }
        i += 1;
    }
    bytes.len()
}

fn scan_csharp_raw_string(code: &str, start: usize) -> usize {
    let open = if code[start..].starts_with("$\"\"\"") {
        start + 4
    } else if code[start..].starts_with("\"\"\"") {
        start + 3
    } else {
        return start + 1;
    };
    if let Some(rel) = code[open..].find("\"\"\"") {
        open + rel + 3
    } else {
        code.len()
    }
}

fn scan_csharp_interpolated(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    let mut depth = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
            i += 1;
            continue;
        }
        if bytes[i] == b'}' && depth > 0 {
            depth -= 1;
            i += 1;
            continue;
        }
        if bytes[i] == b'"' && depth == 0 {
            return (i + 1).min(bytes.len());
        }
        i += 1;
    }
    bytes.len()
}

fn scan_lua_long_bracket(code: &str, start: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let mut eq = 0usize;
    let mut j = start + 1;
    while j < bytes.len() && bytes[j] == b'=' {
        eq += 1;
        j += 1;
    }
    if bytes.get(j) != Some(&b'[') {
        return None;
    }
    let close = format!("]{}{}", "=".repeat(eq), "[");
    let inner_start = j + 1;
    if let Some(rel) = code[inner_start..].find(&close) {
        Some(inner_start + rel + close.len())
    } else {
        Some(code.len())
    }
}

fn highlight_with_rules(code: &str, rules: &dyn HighlightRules) -> String {
    let bytes = code.as_bytes();
    let mut i = 0;
    let mut out = String::new();
    while i < bytes.len() {
        if let Some(from) = rules.line_comment(bytes, i) {
            let start = i;
            i = from;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            push_span(&mut out, "hl-co", &code[start..i]);
            continue;
        }
        if let Some(end) = rules.block_comment(code, i) {
            push_span(&mut out, "hl-co", &code[i..end]);
            i = end;
            continue;
        }
        if let Some(end) = rules.string_end(code, bytes, i) {
            push_span(&mut out, "hl-st", &code[i..end]);
            i = end;
            continue;
        }
        if let Some(from) = rules.preprocessor(bytes, i) {
            let start = i;
            i = from;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            push_span(&mut out, "hl-pp", &code[start..i]);
            continue;
        }
        let c = bytes[i] as char;
        if c.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let ch = bytes[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '.' || ch == '\'' {
                    i += 1;
                } else {
                    break;
                }
            }
            push_span(&mut out, "hl-nu", &code[start..i]);
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let ch = bytes[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            let word = &code[start..i];
            if rules.keywords().contains(&word) {
                push_span(&mut out, "hl-kw", word);
            } else if rules.type_name(word) {
                push_span(&mut out, "hl-ty", word);
            } else {
                out.push_str(&escape_only(word));
            }
            continue;
        }
        let len = code[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&escape_only(&code[i..i + len]));
        i += len;
    }
    out
}

fn push_span(out: &mut String, class: &str, text: &str) {
    out.push_str(&format!("<span class=\"{class}\">"));
    out.push_str(&escape_only(text));
    out.push_str("</span>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpp_keywords_get_class() {
        let h = highlight_html("cpp", "int main() { return 0; }");
        assert!(h.contains("hl-kw"));
        assert!(h.contains("hl-nu"));
    }

    #[test]
    fn csharp_verbatim_raw_and_interpolated_strings() {
        let v = highlight_html("csharp", "var s = @\"a\"\"b\";");
        assert!(v.contains("hl-st"));
        let raw = highlight_html("csharp", "var x = \"\"\"line\"\"\";");
        assert!(raw.contains("hl-st"));
        let interp = highlight_html("csharp", "var y = $\"{n}\";");
        assert!(interp.contains("hl-st"));
        assert!(interp.contains("hl-kw"));
    }

    #[test]
    fn lua_long_comment_and_bracket_string() {
        let c = highlight_html("lua", "--[[ é ]]\nlocal x = [[a]]");
        assert!(c.contains("hl-co"), "{c}");
        assert!(c.contains("hl-st"), "{c}");
    }

    fn plain_text_from_highlighted(code: &str, lang: &str) -> String {
        let mut text = String::new();
        for part in highlight_html(lang, code).split('<') {
            text.push_str(part.split_once('>').map_or(part, |(_, t)| t));
        }
        text
    }

    #[test]
    fn unusual_text_keeps_every_character_cpp() {
        for code in [
            "é = \"ü\\",
            "'\\é",
            "\"é",
            "/* é",
            "/* a */ int é;",
            "→ x // ö",
            "1é",
        ] {
            assert_eq!(plain_text_from_highlighted(code, "cpp"), code);
        }
    }

    #[test]
    fn unusual_text_keeps_every_character_csharp() {
        for code in [
            "@\"ü\\",
            "$\"{é}\"",
            "\"\"\"ą\"\"\"",
            "// é",
            "/* ü */ class é {}",
        ] {
            assert_eq!(plain_text_from_highlighted(code, "csharp"), code);
        }
    }

    #[test]
    fn unusual_text_keeps_every_character_lua() {
        for code in ["-- é\n", "--[[ ü ]]--", "'\\é", "[=[ x\" ]=]", "→ = 1 -- ö"] {
            assert_eq!(plain_text_from_highlighted(code, "lua"), code);
        }
    }
}
