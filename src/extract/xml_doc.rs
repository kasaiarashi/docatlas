//! Hand-written C# XML documentation comment parser and plain-text formatter.
//! Rules: docs/design/symbol-index.md ("C# rules", rule 6). No external XML crate.

#[derive(Debug, Clone)]
enum XmlNode {
    Text(String),
    Element {
        name: String,
        attrs: Vec<(String, String)>,
        children: Vec<XmlNode>,
    },
}

/// Converts a raw C# `///` documentation comment block into plain text.
pub fn parse_xml_doc(raw: &str, comment_skip: &[String]) -> String {
    let cleaned = strip_doc_slashes(raw, comment_skip);
    if cleaned.trim().is_empty() {
        return String::new();
    }

    let rendered = match parse_fragment(&cleaned) {
        Ok(nodes) => render_document(&nodes),
        Err(()) => fallback_plain_text(&cleaned),
    };

    if rendered.chars().any(char::is_alphanumeric) {
        rendered
    } else {
        String::new()
    }
}

/// Strips leading `///` (and up to one following space) from each line and drops `comment_skip` lines.
fn strip_doc_slashes(raw: &str, comment_skip: &[String]) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    for line in normalized.split('\n') {
        let trimmed = line.trim_start();
        let after = if let Some(rest) = trimmed.strip_prefix("///") {
            rest.strip_prefix(' ').unwrap_or(rest)
        } else {
            line
        };
        let check = after.trim_start();
        if comment_skip
            .iter()
            .any(|p| !p.is_empty() && check.starts_with(p.as_str()))
        {
            continue;
        }
        lines.push(after.trim_end());
    }
    lines.join("\n")
}

type OpenElement = (String, Vec<(String, String)>, Vec<XmlNode>);

/// Parses an XML fragment (allowing multiple top-level elements and bare text).
/// Returns `Err(())` when tags are malformed, unclosed, or mismatched.
fn parse_fragment(input: &str) -> Result<Vec<XmlNode>, ()> {
    let mut stack: Vec<OpenElement> = Vec::new();
    let mut root: Vec<XmlNode> = Vec::new();
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    let mut text_start = 0usize;

    let push_node = |stack: &mut Vec<OpenElement>, root: &mut Vec<XmlNode>, node: XmlNode| {
        if let Some((_, _, children)) = stack.last_mut() {
            children.push(node);
        } else {
            root.push(node);
        }
    };

    let flush_text = |text_start: &mut usize,
                      end: usize,
                      stack: &mut Vec<OpenElement>,
                      root: &mut Vec<XmlNode>| {
        if *text_start < end {
            let decoded = decode_entities(&input[*text_start..end]);
            if !decoded.is_empty() {
                push_node(stack, root, XmlNode::Text(decoded));
            }
        }
        *text_start = end;
    };

    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            pos += 1;
            continue;
        }

        // XML comment: <!-- ... -->
        if input[pos..].starts_with("<!--") {
            flush_text(&mut text_start, pos, &mut stack, &mut root);
            let Some(end_rel) = input[pos + 4..].find("-->") else {
                return Err(());
            };
            pos = pos + 4 + end_rel + 3;
            text_start = pos;
            continue;
        }

        // CDATA: <![CDATA[ ... ]]>
        if input[pos..].starts_with("<![CDATA[") {
            flush_text(&mut text_start, pos, &mut stack, &mut root);
            let content_start = pos + 9;
            let Some(end_rel) = input[content_start..].find("]]>") else {
                return Err(());
            };
            let cdata = input[content_start..content_start + end_rel].to_string();
            if !cdata.is_empty() {
                push_node(&mut stack, &mut root, XmlNode::Text(cdata));
            }
            pos = content_start + end_rel + 3;
            text_start = pos;
            continue;
        }

        // Processing instruction: <? ... ?>
        if input[pos..].starts_with("<?") {
            flush_text(&mut text_start, pos, &mut stack, &mut root);
            let Some(end_rel) = input[pos + 2..].find("?>") else {
                return Err(());
            };
            pos = pos + 2 + end_rel + 2;
            text_start = pos;
            continue;
        }

        // Closing tag: </name>
        if input[pos..].starts_with("</") {
            let after_slash = pos + 2;
            if after_slash >= bytes.len()
                || !(bytes[after_slash].is_ascii_alphabetic() || bytes[after_slash] == b'_')
            {
                return Err(());
            }
            flush_text(&mut text_start, pos, &mut stack, &mut root);
            let (name, mut cur) = read_name(input, after_slash)?;
            cur = skip_ws(input, cur);
            if cur >= bytes.len() || bytes[cur] != b'>' {
                return Err(());
            }
            let Some((open_name, attrs, children)) = stack.pop() else {
                return Err(());
            };
            if open_name != name {
                return Err(());
            }
            push_node(
                &mut stack,
                &mut root,
                XmlNode::Element {
                    name: open_name,
                    attrs,
                    children,
                },
            );
            pos = cur + 1;
            text_start = pos;
            continue;
        }

        // Opening or self-closing tag: must start with ASCII letter or `_`, else treat `<` as text.
        if pos + 1 >= bytes.len()
            || !(bytes[pos + 1].is_ascii_alphabetic() || bytes[pos + 1] == b'_')
        {
            pos += 1;
            continue;
        }

        flush_text(&mut text_start, pos, &mut stack, &mut root);
        let (name, mut cur) = read_name(input, pos + 1)?;
        let mut attrs = Vec::new();
        let self_closing;
        loop {
            cur = skip_ws(input, cur);
            if cur >= bytes.len() {
                return Err(());
            }
            if bytes[cur] == b'>' {
                self_closing = false;
                cur += 1;
                break;
            }
            if input[cur..].starts_with("/>") {
                self_closing = true;
                cur += 2;
                break;
            }
            let (attr_name, next) = read_name(input, cur)?;
            cur = skip_ws(input, next);
            if cur >= bytes.len() || bytes[cur] != b'=' {
                return Err(());
            }
            cur = skip_ws(input, cur + 1);
            if cur >= bytes.len() || (bytes[cur] != b'"' && bytes[cur] != b'\'') {
                return Err(());
            }
            let quote = bytes[cur];
            cur += 1;
            let val_start = cur;
            while cur < bytes.len() && bytes[cur] != quote {
                cur += 1;
            }
            if cur >= bytes.len() {
                return Err(());
            }
            let val = decode_entities(&input[val_start..cur]);
            attrs.push((attr_name, val));
            cur += 1;
        }

        if self_closing {
            push_node(
                &mut stack,
                &mut root,
                XmlNode::Element {
                    name,
                    attrs,
                    children: Vec::new(),
                },
            );
        } else {
            stack.push((name, attrs, Vec::new()));
        }
        pos = cur;
        text_start = pos;
    }

    if !stack.is_empty() {
        return Err(());
    }

    flush_text(&mut text_start, bytes.len(), &mut stack, &mut root);
    Ok(root)
}

fn read_name(input: &str, start: usize) -> Result<(String, usize), ()> {
    let bytes = input.as_bytes();
    let mut cur = start;
    while cur < bytes.len()
        && (bytes[cur].is_ascii_alphanumeric() || matches!(bytes[cur], b'_' | b'-' | b':' | b'.'))
    {
        cur += 1;
    }
    if cur == start {
        return Err(());
    }
    Ok((input[start..cur].to_string(), cur))
}

fn skip_ws(input: &str, mut cur: usize) -> usize {
    let bytes = input.as_bytes();
    while cur < bytes.len() && bytes[cur].is_ascii_whitespace() {
        cur += 1;
    }
    cur
}

/// Decodes standard XML named entities and decimal/hex numeric character references.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut pos = 0usize;
    while let Some(rel) = s[pos..].find('&') {
        let amp = pos + rel;
        out.push_str(&s[pos..amp]);
        if let Some(semi_rel) = s[amp + 1..].find(';') {
            let entity = &s[amp + 1..amp + 1 + semi_rel];
            if let Some(ch) = decode_one_entity(entity) {
                out.push(ch);
                pos = amp + 1 + semi_rel + 1;
                continue;
            }
        }
        out.push('&');
        pos = amp + 1;
    }
    out.push_str(&s[pos..]);
    out
}

fn decode_one_entity(entity: &str) -> Option<char> {
    match entity {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let num = entity.strip_prefix('#')?;
            let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                num.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

fn render_document(nodes: &[XmlNode]) -> String {
    // `<inheritdoc/>` gives no comment (C# rule 6).
    if nodes
        .iter()
        .any(|n| matches!(n, XmlNode::Element { name, .. } if name == "inheritdoc"))
    {
        return String::new();
    }

    let mut summary_parts: Vec<String> = Vec::new();
    let mut bare_parts: Vec<String> = Vec::new();
    let mut remarks_parts: Vec<String> = Vec::new();
    let mut returns_parts: Vec<String> = Vec::new();
    let mut param_items: Vec<String> = Vec::new();
    let mut exception_parts: Vec<String> = Vec::new();
    let mut example_parts: Vec<String> = Vec::new();

    for node in nodes {
        match node {
            XmlNode::Text(t) => {
                let text = collapse_inline_whitespace(t);
                if !text.is_empty() {
                    bare_parts.push(text);
                }
            }
            XmlNode::Element {
                name,
                attrs,
                children,
            } => match name.as_str() {
                "summary" => {
                    let s = render_blocks(children);
                    if !s.is_empty() {
                        summary_parts.push(s);
                    }
                }
                "remarks" | "value" => {
                    let s = render_blocks(children);
                    if !s.is_empty() {
                        remarks_parts.push(s);
                    }
                }
                "returns" => {
                    let s = render_blocks(children);
                    if !s.is_empty() {
                        returns_parts.push(format!("Returns: {s}"));
                    }
                }
                "param" | "typeparam" => {
                    let pname = attr_value(attrs, "name").unwrap_or("").trim();
                    let body = render_blocks(children);
                    if !pname.is_empty() && !body.is_empty() {
                        param_items.push(format!("- {pname}: {body}"));
                    } else if !pname.is_empty() {
                        param_items.push(format!("- {pname}"));
                    } else if !body.is_empty() {
                        param_items.push(format!("- {body}"));
                    }
                }
                "exception" => {
                    let ex_type = attr_value(attrs, "cref")
                        .map(strip_cref_prefix)
                        .unwrap_or("")
                        .trim();
                    let body = render_blocks(children);
                    match (ex_type.is_empty(), body.is_empty()) {
                        (false, false) => exception_parts.push(format!("Throws {ex_type}: {body}")),
                        (false, true) => exception_parts.push(format!("Throws {ex_type}")),
                        (true, false) => exception_parts.push(format!("Throws: {body}")),
                        (true, true) => {}
                    }
                }
                "example" => {
                    let ex = render_example(children);
                    if !ex.is_empty() {
                        example_parts.push(ex);
                    }
                }
                "code" => {
                    let code = render_code_block(children);
                    if !code.is_empty() {
                        example_parts.push(code);
                    }
                }
                "para" => {
                    let s = render_blocks(children);
                    if !s.is_empty() {
                        bare_parts.push(s);
                    }
                }
                _ => {
                    let s = render_blocks(children);
                    if !s.is_empty() {
                        bare_parts.push(s);
                    }
                }
            },
        }
    }

    let mut sections: Vec<String> = Vec::new();
    if !summary_parts.is_empty() {
        sections.extend(summary_parts);
    } else if !bare_parts.is_empty() {
        sections.push(bare_parts.join("\n\n"));
    }
    sections.extend(remarks_parts);
    sections.extend(returns_parts);
    if !param_items.is_empty() {
        sections.push(param_items.join("\n"));
    }
    sections.extend(exception_parts);
    sections.extend(example_parts);

    sections.join("\n\n")
}

fn attr_value<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Strips XML doc-comment ID prefixes like `T:`, `M:`, `P:`, `F:`, `E:`, `N:`, `!:`.
fn strip_cref_prefix(cref: &str) -> &str {
    let bytes = cref.as_bytes();
    if bytes.len() >= 2
        && bytes[1] == b':'
        && matches!(bytes[0], b'T' | b'M' | b'P' | b'F' | b'E' | b'N' | b'!')
    {
        &cref[2..]
    } else {
        cref
    }
}

fn backtick(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains('`') {
        format!("`` {trimmed} ``")
    } else {
        format!("`{trimmed}`")
    }
}

/// Renders inline and block XML children into paragraphs separated by `\n\n`.
fn render_blocks(nodes: &[XmlNode]) -> String {
    let mut blocks: Vec<String> = Vec::new();
    let mut inline = String::new();

    let flush_inline = |inline: &mut String, blocks: &mut Vec<String>| {
        let cleaned = collapse_inline_whitespace(inline);
        if !cleaned.is_empty() {
            blocks.push(cleaned);
        }
        inline.clear();
    };

    for node in nodes {
        match node {
            XmlNode::Text(t) => {
                push_text_with_paragraphs(t, &mut inline, &mut blocks);
            }
            XmlNode::Element {
                name,
                attrs,
                children,
            } => match name.as_str() {
                "para" => {
                    flush_inline(&mut inline, &mut blocks);
                    let inner = render_blocks(children);
                    if !inner.is_empty() {
                        blocks.push(inner);
                    }
                }
                "code" => {
                    flush_inline(&mut inline, &mut blocks);
                    let code = render_code_block(children);
                    if !code.is_empty() {
                        blocks.push(code);
                    }
                }
                "list" => {
                    flush_inline(&mut inline, &mut blocks);
                    let list = render_list(children);
                    if !list.is_empty() {
                        blocks.push(list);
                    }
                }
                "c" => {
                    let raw = collect_raw_text(children);
                    let code = backtick(&raw);
                    if !code.is_empty() {
                        inline.push_str(&code);
                    }
                }
                "see" | "seealso" => {
                    let inner = collapse_inline_whitespace(&render_blocks(children));
                    if !inner.is_empty() {
                        inline.push_str(&inner);
                    } else if let Some(cref) = attr_value(attrs, "cref") {
                        inline.push_str(&backtick(strip_cref_prefix(cref)));
                    } else if let Some(langword) = attr_value(attrs, "langword") {
                        inline.push_str(&backtick(langword));
                    } else if let Some(href) = attr_value(attrs, "href") {
                        inline.push_str(href.trim());
                    }
                }
                "paramref" | "typeparamref" => {
                    if let Some(pname) = attr_value(attrs, "name") {
                        inline.push_str(&backtick(pname));
                    }
                }
                "br" => {
                    flush_inline(&mut inline, &mut blocks);
                }
                _ => {
                    let inner = render_blocks(children);
                    if !inner.is_empty() {
                        inline.push_str(&inner);
                    }
                }
            },
        }
    }

    flush_inline(&mut inline, &mut blocks);
    blocks.join("\n\n")
}

fn render_list(nodes: &[XmlNode]) -> String {
    let mut items = Vec::new();
    for node in nodes {
        if let XmlNode::Element { name, children, .. } = node {
            if name == "item" {
                let mut term = String::new();
                let mut desc = String::new();
                let mut other = Vec::new();
                for ch in children {
                    match ch {
                        XmlNode::Element {
                            name: cn,
                            children: cc,
                            ..
                        } if cn == "term" => {
                            term = render_blocks(cc);
                        }
                        XmlNode::Element {
                            name: cn,
                            children: cc,
                            ..
                        } if cn == "description" => {
                            desc = render_blocks(cc);
                        }
                        _ => other.push(ch.clone()),
                    }
                }
                let line = match (term.is_empty(), desc.is_empty()) {
                    (false, false) => format!("- {term}: {desc}"),
                    (false, true) => format!("- {term}"),
                    (true, false) => format!("- {desc}"),
                    (true, true) => {
                        let s = render_blocks(&other);
                        if s.is_empty() {
                            continue;
                        }
                        format!("- {s}")
                    }
                };
                items.push(line);
            }
        }
    }
    items.join("\n")
}

fn render_code_block(children: &[XmlNode]) -> String {
    let raw = collect_raw_text(children);
    indent_block(&raw)
}

fn render_example(children: &[XmlNode]) -> String {
    // If `<example>` contains only `<code>` blocks (and whitespace), keep their exact indentation.
    let only_code = children.iter().all(|n| match n {
        XmlNode::Text(t) => t.trim().is_empty(),
        XmlNode::Element { name, .. } => name == "code",
    });
    if only_code {
        let parts: Vec<String> = children
            .iter()
            .filter_map(|n| match n {
                XmlNode::Element { children: cc, .. } => {
                    let b = render_code_block(cc);
                    if b.is_empty() {
                        None
                    } else {
                        Some(b)
                    }
                }
                _ => None,
            })
            .collect();
        return parts.join("\n\n");
    }

    // Mixed prose and/or code: indent every non-empty line by 2 spaces without double-indenting code blocks.
    let mut parts = Vec::new();
    let mut inline = String::new();
    let flush = |inline: &mut String, parts: &mut Vec<String>| {
        let s = collapse_inline_whitespace(inline);
        if !s.is_empty() {
            parts.push(indent_block(&s));
        }
        inline.clear();
    };
    for node in children {
        match node {
            XmlNode::Element {
                name, children: cc, ..
            } if name == "code" => {
                flush(&mut inline, &mut parts);
                let c = render_code_block(cc);
                if !c.is_empty() {
                    parts.push(c);
                }
            }
            XmlNode::Element {
                name, children: cc, ..
            } if name == "para" => {
                flush(&mut inline, &mut parts);
                let p = render_blocks(cc);
                if !p.is_empty() {
                    parts.push(indent_block(&p));
                }
            }
            other => {
                let s = render_blocks(std::slice::from_ref(other));
                if !s.is_empty() {
                    if !inline.is_empty() && !inline.ends_with(char::is_whitespace) {
                        inline.push(' ');
                    }
                    inline.push_str(&s);
                }
            }
        }
    }
    flush(&mut inline, &mut parts);
    parts.join("\n\n")
}

/// Dedents common leading indentation and indents every non-empty line by 2 spaces.
fn indent_block(raw: &str) -> String {
    let lines: Vec<&str> = raw.split('\n').map(|l| l.trim_end()).collect();
    let first = lines.iter().position(|l| !l.trim().is_empty());
    let last = lines.iter().rposition(|l| !l.trim().is_empty());
    let (Some(first), Some(last)) = (first, last) else {
        return String::new();
    };
    let slice = &lines[first..=last];
    let common = slice
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);

    slice
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                format!("  {}", &l[common.min(l.len())..])
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect_raw_text(nodes: &[XmlNode]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            XmlNode::Text(t) => out.push_str(t),
            XmlNode::Element { children, .. } => out.push_str(&collect_raw_text(children)),
        }
    }
    out
}

fn collapse_inline_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Appends text to the current inline paragraph, splitting on blank lines (`\n\n` with optional
/// whitespace on the empty line) into separate paragraphs.
fn push_text_with_paragraphs(text: &str, inline: &mut String, blocks: &mut Vec<String>) {
    if !text.contains('\n') {
        inline.push_str(text);
        return;
    }
    let mut lines = text.split('\n').peekable();
    let mut saw_blank = false;
    let mut first = true;
    while let Some(line) = lines.next() {
        let is_first = first;
        first = false;
        if line.trim().is_empty() {
            if !inline.trim().is_empty() {
                // Only treat a blank line as a paragraph break when another line follows or
                // there was an earlier line break inside this text node (not a single trailing `\n`).
                if !is_first {
                    saw_blank = true;
                }
            }
            continue;
        }
        if saw_blank {
            let cleaned = collapse_inline_whitespace(inline);
            if !cleaned.is_empty() {
                blocks.push(cleaned);
            }
            inline.clear();
            saw_blank = false;
        }
        if !is_first && !inline.is_empty() && !inline.ends_with(char::is_whitespace) {
            inline.push(' ');
        }
        inline.push_str(line);
        if lines.peek().is_some() {
            inline.push(' ');
        }
    }
    if saw_blank {
        let cleaned = collapse_inline_whitespace(inline);
        if !cleaned.is_empty() {
            blocks.push(cleaned);
        }
        inline.clear();
    }
}

/// Fallback for damaged XML: strips tag-like `<...>` spans and decodes entities.
fn fallback_plain_text(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] == b'<' {
            if input[pos..].starts_with("<!--") {
                if let Some(end_rel) = input[pos + 4..].find("-->") {
                    pos = pos + 4 + end_rel + 3;
                } else {
                    break;
                }
                continue;
            }
            if pos + 1 < bytes.len()
                && (bytes[pos + 1].is_ascii_alphabetic()
                    || matches!(bytes[pos + 1], b'/' | b'!' | b'?' | b'_'))
            {
                // Skip tag until `>` (respecting quoted attribute values).
                let mut cur = pos + 2;
                let mut quote: Option<u8> = None;
                while cur < bytes.len() {
                    let b = bytes[cur];
                    if let Some(q) = quote {
                        if b == q {
                            quote = None;
                        }
                    } else if b == b'"' || b == b'\'' {
                        quote = Some(b);
                    } else if b == b'>' {
                        cur += 1;
                        break;
                    }
                    cur += 1;
                }
                pos = cur;
                continue;
            }
        }
        let ch = input[pos..].chars().next().unwrap();
        out.push(ch);
        pos += ch.len_utf8();
    }

    let decoded = decode_entities(&out);
    let mut paragraphs = Vec::new();
    let mut current = Vec::new();
    for line in decoded.split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join(" "));
                current.clear();
            }
        } else {
            current.push(trimmed);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    paragraphs.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_rule_6_tags_in_order() {
        let raw = r#"
/// <param name="path">The file path to read.</param>
/// <typeparam name="T">The target type.</typeparam>
/// <returns>The parsed <see cref="T:App.Result"/> value.</returns>
/// <remarks>Uses <c>UTF-8</c> and checks <paramref name="path"/>.<para>Second paragraph &amp; more.</para></remarks>
/// <summary>Loads a value from disk.</summary>
/// <exception cref="T:System.IO.IOException">When the file is missing.</exception>
/// <example>
/// <code>
/// var x = Load&lt;int&gt;("a.txt");
/// </code>
/// </example>
"#;
        let out = parse_xml_doc(raw, &[]);
        let expected = "\
Loads a value from disk.

Uses `UTF-8` and checks `path`.

Second paragraph & more.

Returns: The parsed `App.Result` value.

- path: The file path to read.
- T: The target type.

Throws System.IO.IOException: When the file is missing.

  var x = Load<int>(\"a.txt\");";
        assert_eq!(out, expected);
    }

    #[test]
    fn inheritdoc_produces_empty_comment() {
        assert_eq!(parse_xml_doc("/// <inheritdoc/>", &[]), "");
        assert_eq!(
            parse_xml_doc("/// <inheritdoc cref=\"IBase.Run\"/>", &[]),
            ""
        );
    }

    #[test]
    fn damaged_xml_returns_plain_text_without_tags() {
        let raw = "/// <summary>Broken <b>tag &amp; text\n/// <unclosed attr=\"oops";
        assert_eq!(parse_xml_doc(raw, &[]), "Broken tag & text");
    }

    #[test]
    fn decodes_numeric_entities_and_keeps_less_than_in_text() {
        let raw = "/// <summary>True when a < b and &#65; == &#x41;.</summary>";
        assert_eq!(parse_xml_doc(raw, &[]), "True when a < b and A == A.");
    }

    #[test]
    fn skips_configured_comment_skip_lines() {
        let raw = "/// Copyright (c) 2026 Acme\n/// <summary>Real doc.</summary>";
        let skip = vec!["Copyright (c)".to_string()];
        assert_eq!(parse_xml_doc(raw, &skip), "Real doc.");
    }
}
