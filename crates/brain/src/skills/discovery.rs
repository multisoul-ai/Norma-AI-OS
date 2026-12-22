//! 幕僚可用技能目录扫描、YAML frontmatter 提取、去重与斜杠候选项排序。

use super::{DiscoveredSkill, SkillDiscoveryRoots, SkillScope, SlashCandidate};
use norma::orchestration::{InstallPaths, OrchestrationProvider};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const BRAIN_MANAGED_MARKER: &str = "# norma-brain-managed";
const MAX_DESCRIPTION_CHARS: usize = 160;
const PROJECT_SUBDIRS: &[&str] = &[
    ".agents/skills",
    ".claude/skills",
    ".codex/skills",
    ".infcode/skills",
];

pub fn project_skill_subdirs(project_root: &Path) -> Vec<PathBuf> {
    PROJECT_SUBDIRS
        .iter()
        .map(|rel| project_root.join(rel))
        .collect()
}

pub fn default_global_skill_roots(
    home: &Path,
    install_paths: Option<&InstallPaths>,
) -> Vec<PathBuf> {
    let env_override = std::env::var("NORMA_STAFF_SKILLS_DIRS").ok();
    default_global_skill_roots_with_env(home, install_paths, env_override.as_deref())
}

pub fn default_global_skill_roots_with_env(
    home: &Path,
    install_paths: Option<&InstallPaths>,
    override_env: Option<&str>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(raw) = override_env.map(str::trim).filter(|s| !s.is_empty()) {
        for part in std::env::split_paths(raw) {
            if !part.as_os_str().is_empty() && seen.insert(part.clone()) {
                out.push(part);
            }
        }
        return out;
    }

    let defaults = [
        home.join(".agents/skills"),
        home.join(".claude/skills"),
        home.join(".codex/skills"),
        home.join(".gemini/config/skills"),
        home.join(".gemini/antigravity-cli/skills"),
        home.join(".config/opencode/skills"),
        home.join(".infcode/skills"),
    ];
    for path in defaults {
        if seen.insert(path.clone()) {
            out.push(path);
        }
    }
    if let Some(paths) = install_paths {
        for candidate in derived_skill_roots(paths) {
            if seen.insert(candidate.clone()) {
                out.push(candidate);
            }
        }
    }
    out
}

fn derived_skill_roots(paths: &InstallPaths) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in [
        &paths.claude_skill,
        &paths.codex_skill,
        &paths.opencode_skill,
        &paths.infcode_skill,
    ] {
        if let Some(root) = path.parent().and_then(Path::parent) {
            out.push(root.to_path_buf());
        }
    }
    for provider in [
        OrchestrationProvider::Grok,
        OrchestrationProvider::Kimi,
        OrchestrationProvider::ZCode,
        OrchestrationProvider::Pi,
        OrchestrationProvider::Hermes,
        OrchestrationProvider::Antigravity,
    ] {
        if let Some(root) = paths
            .brain_skill_path(provider)
            .and_then(|p| p.parent().and_then(Path::parent).map(Path::to_path_buf))
        {
            out.push(root);
        }
    }
    out
}

/// 扫描项目级与全局级技能目录：优先保留 `preferred_area_id`、其余项目，最后全局技能。
pub fn discover_skills(
    roots: &SkillDiscoveryRoots,
    preferred_area_id: Option<&str>,
    brain_state_root: Option<&Path>,
) -> Vec<DiscoveredSkill> {
    let real_brain = brain_state_root.and_then(canonical_or_lexical);
    let mut seen_names = HashSet::new();
    let mut seen_files = HashSet::new();
    let mut out = Vec::new();

    let ordered_projects = roots
        .project_roots
        .iter()
        .filter(|p| preferred_area_id.is_some_and(|id| id == p.area_id))
        .chain(
            roots
                .project_roots
                .iter()
                .filter(|p| preferred_area_id.is_none_or(|id| id != p.area_id)),
        );

    for proj in ordered_projects {
        let scope = SkillScope::Project {
            area_id: proj.area_id.clone(),
            project_name: proj.project_name.clone(),
        };
        for dir in project_skill_subdirs(&proj.root) {
            scan_skill_root(
                &dir,
                &scope,
                real_brain.as_deref(),
                &mut seen_names,
                &mut seen_files,
                &mut out,
            );
        }
    }

    for dir in &roots.global_roots {
        scan_skill_root(
            dir,
            &SkillScope::Global,
            real_brain.as_deref(),
            &mut seen_names,
            &mut seen_files,
            &mut out,
        );
    }

    out
}

fn scan_skill_root(
    skill_root: &Path,
    scope: &SkillScope,
    real_brain: Option<&Path>,
    seen_names: &mut HashSet<String>,
    seen_files: &mut HashSet<PathBuf>,
    out: &mut Vec<DiscoveredSkill>,
) {
    let Ok(real_root) = skill_root.canonicalize() else {
        return;
    };
    if !real_root.is_dir() || is_inside_brain(&real_root, real_brain) {
        return;
    }
    let Ok(entries) = fs::read_dir(&real_root) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let candidate_file = dir.join("SKILL.md");
        let Ok(real_file) = candidate_file.canonicalize() else {
            continue;
        };
        if !real_file.is_file() || is_inside_brain(&real_file, real_brain) {
            continue;
        }
        let Some(real_dir) = real_file.parent().map(Path::to_path_buf) else {
            continue;
        };
        if is_inside_brain(&real_dir, real_brain) || seen_files.contains(&real_file) {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&real_file) else {
            continue;
        };
        if raw.lines().any(|line| line.trim() == BRAIN_MANAGED_MARKER) {
            continue;
        }
        let fallback_name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .trim();
        let (name, description) = parse_skill_metadata(&raw, fallback_name);
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen_names.insert(key) {
            continue;
        }
        seen_files.insert(real_file.clone());
        out.push(DiscoveredSkill {
            name,
            description,
            skill_dir: real_dir,
            skill_file: real_file,
            scope: scope.clone(),
        });
    }
}

pub(crate) fn canonical_or_lexical(path: &Path) -> Option<PathBuf> {
    match path.canonicalize() {
        Ok(real) => Some(real),
        Err(_) if path.is_absolute() => Some(path.to_path_buf()),
        Err(_) => None,
    }
}

pub(crate) fn is_inside_brain(path: &Path, real_brain: Option<&Path>) -> bool {
    real_brain.is_some_and(|brain| path.starts_with(brain))
}

fn parse_skill_metadata(raw: &str, fallback_name: &str) -> (String, String) {
    let mut name = None;
    let mut desc = None;
    let mut body = raw;
    let trimmed = raw.trim_start_matches('\u{feff}');
    if let Some(after_open) = strip_frontmatter_fence(trimmed) {
        if let Some((yaml, rest)) = split_frontmatter_block(after_open) {
            body = rest;
            (name, desc) = parse_frontmatter_fields(yaml);
        }
    }
    let resolved_name = name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());
    let resolved_desc = desc
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_description(body));
    (
        resolved_name,
        truncate_chars(&resolved_desc, MAX_DESCRIPTION_CHARS),
    )
}

fn strip_frontmatter_fence(text: &str) -> Option<&str> {
    text.strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
}

fn split_frontmatter_block(after_open: &str) -> Option<(&str, &str)> {
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        let bare = line.trim_end_matches(&['\r', '\n'][..]);
        if bare.trim() == "---" {
            return Some((&after_open[..offset], &after_open[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

fn parse_frontmatter_fields(yaml: &str) -> (Option<String>, Option<String>) {
    let lines: Vec<&str> = yaml.lines().collect();
    let mut name = None;
    let mut description = None;
    let mut idx = 0usize;
    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || line.starts_with([' ', '\t']) {
            idx += 1;
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if key == "name" {
                name = Some(unquote_yaml(val));
            } else if key == "description" {
                if matches!(val, ">" | ">-" | "|" | "|-") {
                    let (block, next_idx) = collect_yaml_block(&lines, idx + 1);
                    description = Some(block);
                    idx = next_idx;
                    continue;
                }
                description = Some(unquote_yaml(val));
            }
        }
        idx += 1;
    }
    (name, description)
}

fn collect_yaml_block(lines: &[&str], start: usize) -> (String, usize) {
    let mut parts = Vec::new();
    let mut idx = start;
    while idx < lines.len() {
        let line = lines[idx];
        if line.trim().is_empty() {
            idx += 1;
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            break;
        }
        parts.push(line.trim());
        idx += 1;
    }
    (parts.join(" "), idx)
}

fn unquote_yaml(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return s[1..s.len() - 1].trim().to_owned();
    }
    s.to_owned()
}

fn fallback_description(body: &str) -> String {
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("```") {
            continue;
        }
        return t.to_owned();
    }
    String::new()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn filter_slash_candidates(skills: &[DiscoveredSkill], query: &str) -> Vec<SlashCandidate> {
    let raw_q = query.trim();
    let q = raw_q.to_ascii_lowercase();
    let include_clear = q.is_empty() || "clear".contains(&q) || "清空".contains(raw_q);

    let mut ranked: Vec<(u8, u8, String, &DiscoveredSkill)> = skills
        .iter()
        .filter_map(|skill| {
            let name_lower = skill.name.to_ascii_lowercase();
            let desc_lower = skill.description.to_ascii_lowercase();
            let tier = if q.is_empty() || name_lower == q {
                0
            } else if name_lower.starts_with(&q) {
                1
            } else if name_lower.contains(&q) {
                2
            } else if desc_lower.contains(&q) {
                3
            } else {
                return None;
            };
            let scope_rank = match skill.scope {
                SkillScope::Project { .. } => 0,
                SkillScope::Global => 1,
            };
            Some((tier, scope_rank, name_lower, skill))
        })
        .collect();
    ranked.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));

    let mut out = Vec::with_capacity(ranked.len() + usize::from(include_clear));
    let clear_first =
        include_clear && (q.is_empty() || "clear".starts_with(&q) || "清空".contains(raw_q));
    if clear_first {
        out.push(SlashCandidate::ClearCommand);
    }
    for (_, _, _, skill) in ranked {
        out.push(SlashCandidate::Skill(skill.clone()));
    }
    if include_clear && !clear_first {
        out.push(SlashCandidate::ClearCommand);
    }
    out
}
