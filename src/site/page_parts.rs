//! Which lines of an API page belong to a block of the page writer or to a code block.

use crate::graph::Fence;
use crate::site::markdown::options;
use crate::site::redact::{closed_comments, comments, html_tags};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part<'a> {
    /// A line outside all blocks and code.
    Text,
    /// A line of a code block with an end, outside all blocks.
    Code,
    /// A line of a comment of an author with an end. It is no layout and no heading.
    Comment,
    /// A line of a generated block, the marks too. Has the name of the block.
    Generated(&'a str),
    /// A line of a human block, the marks too. Has the symbol id.
    Human(&'a str),
}

const GENERATED: &str = "<!-- BEGIN GENERATED: ";
const HUMAN: &str = "<!-- BEGIN HUMAN: ";

struct Begin<'a> {
    part: Part<'a>,
    at: usize,
    end_mark: String,
    /// The writer has a block of this name on this page.
    known: bool,
}

/// The mark that opens a block. A line that starts with it counts, and also a mark behind other
/// text when the page writer has a block of this name.
fn begin_mark<'a>(line: &'a str, known: &dyn Fn(&str) -> bool) -> Option<Begin<'a>> {
    [(GENERATED, false), (HUMAN, true)]
        .into_iter()
        .find_map(|(mark, human)| {
            let at = line.find(mark)?;
            let (name, _) = line[at + mark.len()..].split_once(" -->")?;
            let known = if human {
                known(name)
            } else {
                matches!(name, "signature" | "comment" | "nested" | "members")
            };
            let starts = line[..at].trim().is_empty();
            if !starts && (!known || line[..at].ends_with('`')) {
                return None;
            }
            let (part, word) = if human {
                (Part::Human(name), "HUMAN")
            } else {
                (Part::Generated(name), "GENERATED")
            };
            Some(Begin {
                part,
                at,
                end_mark: format!("<!-- END {word}: {name} -->"),
                known,
            })
        })
}

/// The part of each line. A mark without its end opens no block, and a fence without its end
/// opens no code: what follows them stays visible to the gate. A code block that has the mark of
/// a block of the page is no code either, so that a stray fence cannot hide the block.
pub fn page_parts<'a>(lines: &[&'a str], known: &dyn Fn(&str) -> bool) -> Vec<Part<'a>> {
    let mut parts = vec![Part::Text; lines.len()];
    let comment = comment_lines(lines);
    let mut i = 0;
    while i < lines.len() {
        if let Some(begin) = begin_mark(lines[i], known) {
            let end = (i..lines.len()).find(|&j| {
                let from = if j == i { begin.at } else { 0 };
                lines[j][from..].contains(&begin.end_mark)
            });
            if let Some(end) = end {
                parts[i..=end].fill(begin.part);
                i = end + 1;
                continue;
            }
        }
        if comment[i] {
            parts[i] = Part::Comment;
            i += 1;
            continue;
        }
        let mut fence = Fence::default();
        if fence.is_code(lines[i]) {
            let end = (i + 1..lines.len()).find(|&j| {
                fence.is_code(lines[j]);
                !fence.is_open()
            });
            if let Some(end) = end {
                if !lines[i + 1..end]
                    .iter()
                    .any(|l| begin_mark(l, known).is_some_and(|b| b.known))
                {
                    parts[i..=end].fill(Part::Code);
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    parts
}

/// The lines that start inside a comment with an end, and those that start with one.
fn comment_lines(lines: &[&str]) -> Vec<bool> {
    let mut found = vec![false; lines.len()];
    let (text, starts) = joined(lines.iter().copied());
    for at in closed_comments(&text) {
        let first = starts.partition_point(|s| *s <= at.start) - 1;
        let behind = starts.partition_point(|s| *s < at.end);
        found[first + 1..behind].fill(true);
        found[first] |= text[starts[first]..at.start].trim().is_empty();
    }
    found
}

/// The lines as one text, and where each of them starts in it.
fn joined<'l>(lines: impl Iterator<Item = &'l str>) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut starts = Vec::new();
    for line in lines {
        starts.push(text.len());
        text.push_str(line.trim_end());
        text.push('\n');
    }
    (text, starts)
}

/// True for a line that looks like a heading of level 1 or 2. `Hidden::ends_at` says whether it
/// ends a part that is left out.
pub fn is_chapter(line: &str) -> bool {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    (1..=2).contains(&level) && line[level..].starts_with([' ', '\t'])
}

/// A part of the page that a build leaves out: the entry of a member or the orphaned symbols.
/// It is the one rule for where such a part ends. In doubt the text stays out.
pub struct Hidden<'a> {
    lines: &'a [&'a str],
    parts: &'a [Part<'a>],
    /// The markdown from the start of the part, with empty lines for the blocks in it.
    whole: Reading,
    /// The markdown behind the last block, which the site renders by itself.
    piece: Reading,
}

impl<'a> Hidden<'a> {
    pub fn new(lines: &'a [&'a str], parts: &'a [Part<'a>]) -> Self {
        Hidden {
            lines,
            parts,
            whole: Reading::from(0),
            piece: Reading::from(0),
        }
    }

    /// The part starts at this line.
    pub fn start(&mut self, line: usize) {
        self.whole = Reading::from(line);
        self.piece = Reading::from(line);
    }

    /// True when the markdown parser reads the line as a heading of the page: not in code, also
    /// not in a fence without an end, not in a comment and not between the tags of raw HTML.
    pub fn ends_at(&mut self, line: usize) -> bool {
        if !matches!(self.parts[line], Part::Text) {
            return false;
        }
        let behind_block = (self.piece.from..line)
            .rev()
            .find(|&i| is_block(self.parts[i]))
            .map(|i| i + 1);
        if let Some(from) = behind_block {
            self.piece = Reading::from(from);
        }
        self.whole.is_heading(self.lines, self.parts, line)
            && self.piece.is_heading(self.lines, self.parts, line)
    }
}

fn is_block(part: Part) -> bool {
    matches!(part, Part::Generated(_) | Part::Human(_))
}

/// The headings of the lines from `from` up to `upto`, as the markdown parser reads them.
struct Reading {
    from: usize,
    upto: usize,
    headings: BTreeSet<usize>,
}

impl Reading {
    fn from(from: usize) -> Self {
        Reading {
            from,
            upto: from,
            headings: BTreeSet::new(),
        }
    }

    fn is_heading(&mut self, lines: &[&str], parts: &[Part], line: usize) -> bool {
        if line >= self.upto {
            // What stands behind a line does not change it. Twice as many lines each time, so
            // that the time grows with the length of the part.
            self.upto = lines.len().min(line + 1 + (line + 1 - self.from));
            let at = self.from..self.upto;
            let (text, starts) = joined(at.map(|i| match parts[i] {
                part if is_block(part) => "",
                _ => lines[i],
            }));
            self.headings = headings(&text)
                .into_iter()
                .map(|at| self.from + starts.partition_point(|s| *s <= at) - 1)
                .collect();
        }
        self.headings.contains(&line)
    }
}

/// Elements that can stand around other blocks. A name such as `T` in `Vec<T>` is none of them.
const CONTAINERS: &[&str] = &[
    "article",
    "aside",
    "blockquote",
    "center",
    "details",
    "dialog",
    "div",
    "dl",
    "fieldset",
    "figure",
    "footer",
    "form",
    "header",
    "main",
    "nav",
    "ol",
    "pre",
    "script",
    "section",
    "style",
    "svg",
    "table",
    "template",
    "textarea",
    "ul",
];

/// Where the `#` headings stand that are in no other block, comment or element.
fn headings(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut html: Vec<Range<usize>> = Vec::new();
    let mut depth = 0usize;
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::FootnoteDefinition(_)) => {
                depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::FootnoteDefinition) => {
                depth -= 1;
            }
            Event::Start(Tag::Heading { .. })
                if depth == 0 && text[range.start..].trim_start().starts_with('#') =>
            {
                found.push(range.start);
            }
            Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_) => html.push(range),
            _ => {}
        }
    }
    if found.is_empty() {
        return found;
    }
    // Without an end, a comment or an element goes on to the end of the text.
    let mut inside: Vec<Range<usize>> = comments(text)
        .into_iter()
        .map(|(open, end)| open..end.unwrap_or(text.len()))
        .collect();
    let mut open: Vec<(String, usize)> = Vec::new();
    for at in html {
        for tag in html_tags(&text[at.clone()]) {
            let start = at.start + tag.range.start;
            let name = tag.name.trim_start_matches('/');
            if !CONTAINERS.contains(&name) || inside.iter().any(|c| c.contains(&start)) {
                continue;
            }
            if !tag.name.starts_with('/') {
                open.push((tag.name, start));
            } else if let Some(i) = open.iter().rposition(|(n, _)| n == name) {
                inside.push(open[i].1..start);
                open.truncate(i);
            }
        }
    }
    inside.extend(open.first().map(|(_, start)| *start..text.len()));
    found.retain(|at| !inside.iter().any(|i| i.contains(at)));
    found
}

/// The lines of the orphaned symbols, which no build shows.
pub fn orphan_lines(lines: &[&str], parts: &[Part]) -> Vec<bool> {
    let mut hidden = Hidden::new(lines, parts);
    let mut on = false;
    (0..lines.len())
        .map(|i| {
            if parts[i] == Part::Text {
                let line = lines[i].trim_end();
                if line == ORPHANS {
                    if !on || hidden.ends_at(i) {
                        hidden.start(i);
                    }
                    on = true;
                } else if on && is_chapter(line) {
                    on = !hidden.ends_at(i);
                }
            }
            on
        })
        .collect()
}

pub const ORPHANS: &str = "## Orphaned Symbols";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_cannot_hide_a_block_of_the_page() {
        let known = |id: &str| id == "A::F()";
        let example = ["```", "<!-- BEGIN HUMAN: id -->", "```"];
        assert_eq!(page_parts(&example, &known), [Part::Code; 3]);
        // A stray fence and the fence of a signature behind it.
        let stray = [
            "```",
            "<!-- BEGIN HUMAN: A::F() -->",
            "```",
            "<!-- END HUMAN: A::F() -->",
        ];
        assert_eq!(page_parts(&stray, &known)[1..], [Part::Human("A::F()"); 3]);
        assert_eq!(page_parts(&["```", "## x"], &known), [Part::Text; 2]);
    }
}
