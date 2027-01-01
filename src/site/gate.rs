//! Audience gating: removes what a build must not show before the graph is linked, so that no later
//! step (navigation, search index, lists) can name it. Contract: docs/design/site.md §Audience gating.

use crate::config::Audience;
use crate::graph::{Fence, Graph, Node};
use crate::pages::names::PageSymbols;
use crate::pages::writer::build_signature_code;
use crate::site::page_parts::{is_chapter, page_parts, Hidden, Part, ORPHANS};
use crate::symbols::{Symbol, SymbolIndex};
use std::collections::{BTreeMap, BTreeSet};

/// Removes the nodes and members above `level`. Returns the ids of the removed nodes.
pub fn apply(
    graph: &mut Graph,
    audience: &Audience,
    level: usize,
    index: Option<&SymbolIndex>,
    pages: &PageSymbols,
) -> Result<BTreeSet<String>, String> {
    let rank = |name: &str| audience.levels.iter().position(|l| l == name);
    let mut gated = BTreeSet::new();
    for (id, node) in &graph.nodes {
        let name = match node.meta.get("audience") {
            Some(name) => name.as_str(),
            None => audience.page_level(),
        };
        let node_level = rank(name).ok_or_else(|| {
            format!(
                "{}: audience \"{name}\" is not in [audience] levels ({})",
                crate::site::redact::file_of(&graph.root, id).display(),
                audience.levels.join(", ")
            )
        })?;
        if node_level > level {
            gated.insert(id.clone());
        }
    }
    graph.nodes.retain(|id, _| !gated.contains(id));
    // The last level sees every member.
    if level + 1 >= audience.levels.len() || !graph.nodes.values().any(Node::is_api) {
        return Ok(gated);
    }

    // A page has no level for a member (decision D13).
    let index = index.ok_or(
        "a build that is not for the last audience level needs the symbol index: run `docatlas index` or pass --index",
    )?;
    let mut unknown = Vec::new();
    for (id, node) in graph.nodes.iter_mut().filter(|(_, n)| n.is_api()) {
        let Some(found) = pages.of_page(node).map(|i| &index.symbols[i]) else {
            unknown.push(id.clone());
            continue;
        };
        let shown = |s: &Symbol| rank(&s.audience).is_some_and(|r| r <= level);
        if !shown(found) {
            // The page is older than the index, which has the level of now.
            unknown.push(id.clone());
            continue;
        }
        let kept: Vec<&Symbol> = found.members.iter().filter(|m| shown(m)).collect();
        let keep: BTreeSet<&str> = kept.iter().map(|m| m.id.as_str()).collect();
        let ids: BTreeSet<&str> = found.members.iter().map(|m| m.id.as_str()).collect();
        if strip_members(node, &keep, &ids) {
            // Only the file: nobody knows the level of the note.
            eprintln!(
                "warn: {}: a note is left out: its id is no member of the page",
                crate::site::redact::file_of(&graph.root, id).display()
            );
        }
        if found.members.len() > kept.len() {
            let all: Vec<&Symbol> = found.members.iter().collect();
            replace_signature(
                node,
                &build_signature_code(found, &all),
                &build_signature_code(found, &kept),
            );
        }
    }
    for id in unknown {
        eprintln!("warn: {id} is left out: the symbol index has no public declaration for it");
        graph.nodes.remove(&id);
        gated.insert(id);
    }
    Ok(gated)
}

/// Why the text of a page is left out at some line.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    Gated,
    /// The entry of a note whose id the page does not know.
    Unknown,
    Orphans,
}

/// Removes the declaration and the notes of each member that is not in `keep`, all orphans, and
/// the notes with an id that the page does not know. `all` has the members that the index knows.
/// Returns true when it removed such an unknown note outside the orphans.
fn strip_members(node: &mut Node, keep: &BTreeSet<&str>, all: &BTreeSet<&str>) -> bool {
    let lines: Vec<&str> = node.lines.iter().map(|l| l.trim_end()).collect();
    // The members of the page: a heading with one of these names is never one of the author.
    let mut listed: BTreeSet<&str> = all.clone();
    let mut in_block = false;
    let mut fence = Fence::default();
    for line in &lines {
        if *line == "<!-- BEGIN GENERATED: members -->" {
            in_block = true;
        } else if *line == "<!-- END GENERATED: members -->" {
            in_block = false;
        } else if in_block && !fence.is_code(line) {
            listed.extend(line.strip_prefix("### ").map(str::trim));
        }
    }
    let symbol = node.meta.get("symbol").map_or("", String::as_str);
    let gated = |id: &str| listed.contains(id) && !keep.contains(id);
    let known = |id: &str| id == symbol || listed.contains(id);
    let parts = page_parts(&lines, &known);
    let unknown: BTreeSet<&str> = parts
        .iter()
        .filter_map(|part| match part {
            Part::Human(id) if !known(id) => Some(*id),
            _ => None,
        })
        .collect();
    // The heading that the page writer puts in front of a note.
    let has_note = |at: usize, id: &str| {
        lines[at + 1..]
            .iter()
            .find(|l| !l.is_empty())
            .is_some_and(|l| *l == format!("<!-- BEGIN HUMAN: {id} -->"))
    };

    let mut drop = vec![false; lines.len()];
    let mut unknown_note = false;
    let mut in_members = false;
    let mut out: Option<Out> = None;
    let mut hidden = Hidden::new(&lines, &parts);
    // In the block of the members, the entry of a left out member.
    let mut dropping = false;
    let mut fence = Fence::default();
    for (i, line) in lines.iter().enumerate() {
        match parts[i] {
            // A heading inside a note belongs to the note.
            Part::Human(id) => {
                let lost = !known(id);
                unknown_note |= lost && matches!(out, None | Some(Out::Unknown));
                drop[i] = out.is_some() || lost || gated(id);
            }
            Part::Generated(name) => {
                if *line == "<!-- BEGIN GENERATED: members -->" {
                    in_members = true;
                    dropping = false;
                    out = out.filter(|o| *o == Out::Orphans);
                    fence = Fence::default();
                } else if *line == "<!-- END GENERATED: members -->" {
                    dropping = false;
                } else if name == "members" {
                    let code = fence.is_code(line);
                    if let Some(id) = line.strip_prefix("### ").map(str::trim) {
                        // A stray fence in the comment above cannot show a left out member.
                        if !code || gated(id) {
                            dropping = !keep.contains(id);
                        }
                    }
                }
                drop[i] = dropping || out.is_some();
            }
            Part::Code => drop[i] = out.is_some(),
            Part::Text | Part::Comment => {
                if parts[i] == Part::Comment {
                    // No heading, so the state stays.
                } else if *line == ORPHANS {
                    // What is open in front of an uncertain heading can go on behind it.
                    if out.is_none() || hidden.ends_at(i) {
                        hidden.start(i);
                    }
                    out = Some(Out::Orphans);
                } else if is_chapter(line) {
                    if out.is_none() || hidden.ends_at(i) {
                        out = None;
                        in_members |= *line == "## Member Documentation";
                    }
                } else if let Some(id) = line.strip_prefix("### ").map(str::trim) {
                    // Another heading of level 3 stays with the entry that it stands in.
                    let entry = (in_members && listed.contains(id)) || unknown.contains(id);
                    if entry
                        && out != Some(Out::Orphans)
                        && (out.is_none() || has_note(i, id) || hidden.ends_at(i))
                    {
                        hidden.start(i);
                        out = if unknown.contains(id) {
                            unknown_note = true;
                            Some(Out::Unknown)
                        } else {
                            (!keep.contains(id)).then_some(Out::Gated)
                        };
                    }
                }
                // A note without an end: nothing behind its mark can be told apart.
                let open_note = line
                    .split_once("<!-- BEGIN HUMAN: ")
                    .and_then(|(_, l)| l.split_once(" -->"))
                    .is_some_and(|(id, _)| gated(id));
                if open_note {
                    drop[i..].fill(true);
                    break;
                }
                drop[i] = out.is_some();
            }
        }
    }
    remove_lines(node, &drop);
    unknown_note
}

/// Removes lines and keeps the slugs of the sections that stay, so that `id#slug` names the same
/// text in every build.
fn remove_lines(node: &mut Node, drop: &[bool]) {
    if !drop.contains(&true) {
        return;
    }
    // new[i] is the number of kept lines before line i.
    let mut new = Vec::with_capacity(drop.len() + 1);
    let mut kept = 0;
    for d in drop {
        new.push(kept);
        kept += usize::from(!d);
    }
    new.push(kept);
    node.sections.retain(|s| !drop[s.start]);
    for s in &mut node.sections {
        s.start = new[s.start];
        s.end = new[s.end];
    }
    let mut i = 0;
    node.lines.retain(|_| {
        i += 1;
        !drop[i - 1]
    });
}

/// The signature block of a function group shows each overload.
fn replace_signature(node: &mut Node, old: &str, new: &str) {
    let mark =
        |l: &String, word: &str| l.trim_end() == format!("<!-- {word} GENERATED: signature -->");
    let (Some(begin), Some(end)) = (
        node.lines.iter().position(|l| mark(l, "BEGIN")),
        node.lines.iter().position(|l| mark(l, "END")),
    ) else {
        return;
    };
    if old == new || end < begin {
        return;
    }
    // Between the marks: fence, code, fence.
    let mut lines: BTreeMap<usize, bool> = (begin + 2..end.saturating_sub(1))
        .map(|i| (i, true))
        .collect();
    for (offset, text) in new.lines().enumerate() {
        let i = begin + 2 + offset;
        if lines.insert(i, false) != Some(true) {
            // More lines than before cannot happen with a page of this index. Show none of them.
            lines.remove(&i);
            break;
        }
        node.lines[i] = text.to_string();
    }
    let mut drop = vec![false; node.lines.len()];
    for (i, d) in lines {
        drop[i] = d;
    }
    remove_lines(node, &drop);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::parse_node;
    use std::path::Path;

    #[test]
    fn strips_a_member_with_its_notes_and_keeps_the_slugs() {
        let text = "---\nsymbol: A\n---\n# A\n\n## Members\n\n<!-- BEGIN GENERATED: members -->\n### A::F(int*)\n\n```cpp\nvoid F(int*);\n```\n\n### A::F(int&)\n\n```cpp\nvoid F(int&);\n```\n<!-- END GENERATED: members -->\n\n## Member Documentation\n\n### A::F(int*)\n\n<!-- BEGIN HUMAN: A::F(int*) -->\nsecret\n### Usage\n```\nsecret\n<!-- END HUMAN: A::F(int*) -->\n\n### A::F(int&)\n\n<!-- BEGIN HUMAN: A::F(int&) -->\n### Usage\nshown\n<!-- END HUMAN: A::F(int&) -->\n\n## Orphaned Symbols\n\n### A::Old()\n\n<!-- BEGIN HUMAN: A::Old() -->\nsecret\n<!-- END HUMAN: A::Old() -->\n";
        let mut n = parse_node(Path::new("/r"), Path::new("/r/A.md"), text);
        let all = ["A::F(int*)", "A::F(int&)"].into();
        strip_members(&mut n, &["A::F(int&)"].into(), &all);
        let body = n.lines.join("\n");
        assert!(!body.contains("secret") && !body.contains("int*"), "{body}");
        assert!(body.contains("shown") && body.contains("END GENERATED: members"));
        assert!(!body.contains("Orphaned"));
        let member = n.sections.iter().find(|s| s.slug == "a-f-int-2").unwrap();
        assert_eq!(n.lines[member.start], "### A::F(int&)");
        assert!(n.sections.iter().all(|s| s.end <= n.lines.len()));
    }
}
