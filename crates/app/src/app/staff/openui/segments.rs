//! Parse just top-level OpenUI fences. The persisted message stays ordinary StaffPart::Text.
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
use serde::{Deserialize, Serialize};

const MAX_BYTES: usize = 32 * 1024;
const MAX_BLOCKS: usize = 8;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct View {
    pub kind: Kind,
    pub title: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Copy, Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Report,
    Comparison,
    Progress,
}

impl Kind {
    pub(super) fn statuses(self) -> [Status; 3] {
        use Status::*;
        match self {
            Kind::Report => [Passed, Failed, Uncovered],
            Kind::Comparison => [Preferred, Alternative, Deferred],
            Kind::Progress => [Done, Active, Pending],
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    pub label: String,
    pub detail: String,
    pub status: Status,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Status {
    Passed,
    Failed,
    Uncovered,
    Preferred,
    Alternative,
    Deferred,
    Done,
    Active,
    Pending,
}

pub(crate) fn message_key(epoch: u64, seq: Option<u64>, round: u64, pos: usize) -> String {
    match seq {
        Some(seq) => format!("ws-staff-md-{epoch}-seq-{seq}-{pos}"),
        None => format!("ws-staff-md-{epoch}-stream-{round}-{pos}"),
    }
}

fn valid_text(s: &str, limit: usize, multiline: bool) -> bool {
    (multiline || !s.trim().is_empty())
        && s.chars().count() <= limit
        && !s
            .chars()
            .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\t' | '\r')))
}

impl View {
    fn parse(body: &str) -> Option<Self> {
        if body.len() > MAX_BYTES {
            return None;
        }
        // Derived structs also accept positional arrays and unit enums accept tagged
        // objects. Check the wire shape, retaining the typed parse for duplicate keys.
        let view: Self = serde_json::from_str(body).ok()?;
        let wire: serde_json::Value = serde_json::from_str(body).ok()?;
        wire.get("kind")?.as_str()?;
        for row in wire.get("rows")?.as_array()? {
            row.get("status")?.as_str()?;
        }
        (valid_text(&view.title, 96, false)
            && view.rows.len() <= 40
            && view.rows.iter().all(|row| {
                view.kind.statuses().contains(&row.status)
                    && valid_text(&row.label, 120, false)
                    && valid_text(&row.detail, 600, true)
            }))
        .then_some(view)
    }
}

#[derive(Debug)]
pub(super) enum Part<'a> {
    Markdown(&'a str),
    Waiting,
    View(View),
    Fallback(&'a str),
}

fn block(raw: &str, streaming: bool) -> Part<'_> {
    let (head, rest) = raw.split_once('\n').unwrap_or((raw, ""));
    let marker = head.trim_start().trim_end_matches(|c| c != '`' && c != '~');
    // cmark auto-closes a code fence at EOF. Only a physical closing line permits rendering.
    let tail = rest.trim_end_matches(['\r', '\n']);
    let line = tail.rsplit('\n').next().unwrap_or_default();
    let marker_line = line.trim_start_matches(' ');
    let last = marker_line.trim_end_matches([' ', '\t']);
    let closed = line.len() - marker_line.len() <= 3
        && last.starts_with(marker)
        && last.bytes().all(|c| Some(&c) == marker.as_bytes().first());
    if streaming {
        return Part::Waiting;
    }
    if !closed {
        return Part::Fallback(rest);
    }
    let body = &tail[..tail.len() - line.len()];
    View::parse(body).map_or(Part::Fallback(body), Part::View)
}

pub(super) fn split(source: &str, streaming: bool) -> Vec<Part<'_>> {
    if !source.contains("openui") {
        return vec![Part::Markdown(source)];
    }
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut count = 0;
    for (event, range) in Parser::new(source).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0
                    && matches!(tag, Tag::CodeBlock(CodeBlockKind::Fenced(ref info)) if info.as_ref() == "openui")
                {
                    if !source[start..range.start].trim().is_empty() {
                        parts.push(Part::Markdown(&source[start..range.start]));
                    }
                    if count >= MAX_BLOCKS {
                        // Only preview this excess block. Subsequent content (including
                        // fenced code) stays in the ordinary Markdown renderer.
                        parts.push(Part::Fallback(&source[range.clone()]));
                        start = range.end;
                        break;
                    }
                    count += 1;
                    parts.push(block(&source[range.clone()], streaming));
                    start = range.end;
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if start == 0 || !source[start..].trim().is_empty() {
        parts.push(Part::Markdown(&source[start..]));
    }
    parts
}

#[cfg(test)]
#[path = "../../../../tests/unit/staff/openui_segments.rs"]
mod tests;
