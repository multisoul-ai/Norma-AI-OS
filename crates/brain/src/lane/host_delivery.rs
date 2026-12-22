//! 只信当前派发的原生执行事件和宿主自己读取的产物。回包是待核验的声明。
use crate::knowledge_map::hosted::{chain, digest};
use norma::protocol::{HostAttempt, HostCheck, KnowledgeMap};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    attempt_id: String,
    turn_id: String,
    node_id: String,
    pub outcome: String,
    pub summary: String,
    pub evidence: Vec<String>,
}

fn bounded(text: &str, ids: &[String]) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= 360
        && ids.len() <= 16
        && ids.iter().all(|id| !id.is_empty() && id.len() <= 128)
}

pub fn parse(text: &str, a: &HostAttempt) -> Option<Candidate> {
    const PREFIX: &str = "NORMA_RESULT_V1 ";
    let line = text.trim_end().lines().last()?;
    if line.len() > 8192
        || text.matches(PREFIX).count() != 1
        || !text[..text.trim_end().len() - line.len()]
            .matches("```")
            .count()
            .is_multiple_of(2)
    {
        return None;
    }
    let r: Candidate = serde_json::from_str(line.strip_prefix(PREFIX)?).ok()?;
    (r.attempt_id == a.id
        && r.turn_id == a.turn_id
        && r.node_id == a.node_id
        && matches!(r.outcome.as_str(), "continue" | "submitted" | "blocked")
        && bounded(&r.summary, &r.evidence))
    .then_some(r)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    attempt_id: String,
    review_id: String,
    pub decision: String,
    pub reason: String,
    evidence: Vec<String>,
}

pub fn review(reply: &str, a: &HostAttempt) -> Option<Review> {
    if reply.len() > 8192 {
        return None;
    }
    let r: Review = serde_json::from_str(reply.trim()).ok()?;
    (a.review_id.as_ref() == Some(&r.review_id)
        && a.id == r.attempt_id
        && bounded(&r.reason, &r.evidence)
        && matches!(r.decision.as_str(), "pass" | "rework" | "blocked")
        && (r.decision != "pass" || (!a.evidence.is_empty() && a.evidence == r.evidence)))
        .then_some(r)
}

pub fn check(map: &KnowledgeMap, index: usize) -> Option<&HostCheck> {
    let order = chain(map)?;
    let checks = &map.host_schedule.as_ref()?.checks;
    if checks.len() + 1 != order.len() {
        return None;
    }
    checks
        .get(order.iter().position(|i| *i == index)?)
        .filter(|c| {
            !c.artifact.as_os_str().is_empty()
                && c.artifact
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
                && !c.success.trim().is_empty()
                && !c.command.trim().is_empty()
                && !c
                    .command
                    .contains([';', '|', '&', '\n', '\r', '`', '$', '<', '>'])
        })
}

/// 试点只接收小型文本产物，拒绝软链接和跨根路径。正文只放入隔离复核请求。
pub fn artifact(root: &Path, check: &HostCheck) -> Option<(String, String)> {
    use std::io::Read;
    let base = root.canonicalize().ok()?;
    let path = base.join(&check.artifact);
    if check
        .artifact
        .components()
        .any(|p| !matches!(p, Component::Normal(_)))
    {
        return None;
    }
    let mut current = base;
    for part in check.artifact.components() {
        current.push(part);
        match current.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() || (!meta.is_dir() && !meta.is_file()) => {
                return None
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Some(("absent".into(), String::new()))
            }
            Err(_) => return None,
            _ => {}
        }
    }
    let file = std::fs::File::open(&path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut data = String::new();
    file.take(65537).read_to_string(&mut data).ok()?;
    (data.len() <= 65536).then(|| (digest(&data), data))
}

#[derive(Default)]
pub struct Checks {
    pending: Option<(String, String)>,
    pub verified: Option<(String, String)>,
    seen: std::collections::BTreeSet<String>,
}

impl Checks {
    pub fn observe(&mut self, u: &Value, root: &Path, check: &HostCheck) {
        let Some(id) = u["toolCallId"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 128)
        else {
            return;
        };
        if u["sessionUpdate"] == "tool_call" {
            self.verified = None;
            self.pending = None;
            if !self.seen.insert(id.to_owned())
                || u["kind"] != "execute"
                || u["rawInput"]["command"] != check.command
                || u["rawInput"]["cwd"].as_str().map(PathBuf::from).as_deref() != Some(root)
                || u["_meta"]["is_mcp_tool_call"] == true
            {
                return;
            }
            if let Some((hash, text)) = artifact(root, check).filter(|(_, s)| !s.trim().is_empty())
            {
                drop(text);
                self.pending = Some((id.into(), hash));
            }
        } else if u["sessionUpdate"] == "tool_call_update"
            && self.pending.as_ref().is_some_and(|(i, _)| i == id)
            && matches!(u["status"].as_str(), Some("completed" | "failed"))
        {
            let Some((_, hash)) = self.pending.take() else {
                return;
            };
            let term = &u["_meta"]["terminal_exit"];
            let raw = &u["rawOutput"]["exit_code"];
            let ok = if term.is_null() {
                raw.as_i64() == Some(0)
            } else {
                term["terminal_id"] == id
                    && term["signal"].is_null()
                    && term["exit_code"].as_i64() == Some(0)
                    && (raw.is_null() || raw.as_i64() == Some(0))
            };
            let output = u["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["content"]["text"].as_str().or_else(|| v["text"].as_str()));
            if ok
                && u["status"] == "completed"
                && output
                    .flat_map(str::lines)
                    .any(|l| l.trim() == check.success)
                && artifact(root, check).is_some_and(|(s, _)| s == hash)
            {
                self.verified = Some((id.into(), hash));
            }
        }
    }
}
