//! 幕僚输入框斜杠查询解析、`/clear` 严格匹配、提交分流与技能正文安全加载。

use super::discovery::{canonical_or_lexical, is_inside_brain};
use super::{LoadedSkillInstruction, ParsedComposerSubmission, SkillUnavailableReason, SlashQuery};
use std::fs;
use std::path::Path;

const MAX_SKILL_BODY_BYTES: usize = 64 * 1024;

/// 仅当文本以 `/` 开头且光标位于首个 `/` 词段内（无空白、无第二个 `/`）时返回补全查询。
pub fn parse_slash_query(text: &str, cursor_byte: usize) -> Option<SlashQuery> {
    if !text.starts_with('/') || cursor_byte > text.len() || !text.is_char_boundary(cursor_byte) {
        return None;
    }
    let before = &text[..cursor_byte];
    if !before.starts_with('/') || before.chars().any(char::is_whitespace) {
        return None;
    }
    let token_end = text[cursor_byte..]
        .find(char::is_whitespace)
        .map_or(text.len(), |rel| cursor_byte + rel);
    let token = &text[..token_end];
    let after_slash = &token[1..];
    if after_slash.contains('/') {
        return None;
    }
    Some(SlashQuery {
        query: text[1..cursor_byte].to_owned(),
        replace_range: 0..token_end,
    })
}

/// 仅整条无附件、无已选技能胶囊的 `/clear` 在本地触发清空确认弹窗。
pub fn is_exact_clear_command(text: &str, has_images: bool, has_selected_skill: bool) -> bool {
    !has_images && !has_selected_skill && text.trim() == "/clear"
}

/// 解析幕僚输入框提交动作：区分本地 `/clear`、显式调用技能、以及普通聊天（含文件路径与句中斜杠）。
pub fn parse_composer_submission(
    text: &str,
    has_images: bool,
    selected_skill: Option<&str>,
) -> ParsedComposerSubmission {
    if is_exact_clear_command(text, has_images, selected_skill.is_some()) {
        return ParsedComposerSubmission::ClearConversation;
    }
    if let Some(skill_name) = selected_skill {
        return ParsedComposerSubmission::InvokeSkill {
            skill_name: skill_name.to_owned(),
            user_prompt: text.trim().to_owned(),
        };
    }
    let trimmed = text.trim_start();
    if !trimmed.starts_with('/') {
        return ParsedComposerSubmission::PlainMessage;
    }
    let (token, rest) = match trimmed.find(char::is_whitespace) {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].trim()),
        None => (trimmed, ""),
    };
    let Some(name) = token.strip_prefix('/') else {
        return ParsedComposerSubmission::PlainMessage;
    };
    if name.eq_ignore_ascii_case("clear") {
        return ParsedComposerSubmission::PlainMessage;
    }
    if is_valid_slash_skill_name(name) {
        ParsedComposerSubmission::InvokeSkill {
            skill_name: name.to_owned(),
            user_prompt: rest.to_owned(),
        }
    } else {
        ParsedComposerSubmission::PlainMessage
    }
}

fn is_valid_slash_skill_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// 后台复验技能文件真实存在、未落入 `brain_state_root` 且内容非空，超长时按 UTF-8 字符边界安全截断。
pub fn load_skill_instruction(
    skill_name: &str,
    skill_file: &Path,
    brain_state_root: Option<&Path>,
) -> Result<LoadedSkillInstruction, SkillUnavailableReason> {
    let real_brain = brain_state_root.and_then(canonical_or_lexical);
    let real_file = match skill_file.canonicalize() {
        Ok(p) => p,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(SkillUnavailableReason::MissingFile(skill_name.to_owned()));
        }
        Err(err) => {
            return Err(SkillUnavailableReason::Unreadable {
                name: skill_name.to_owned(),
                detail: err.to_string(),
            });
        }
    };
    if !real_file.is_file() {
        return Err(SkillUnavailableReason::MissingFile(skill_name.to_owned()));
    }
    let Some(real_dir) = real_file.parent().map(Path::to_path_buf) else {
        return Err(SkillUnavailableReason::MissingFile(skill_name.to_owned()));
    };
    if is_inside_brain(&real_file, real_brain.as_deref())
        || is_inside_brain(&real_dir, real_brain.as_deref())
    {
        return Err(SkillUnavailableReason::ForbiddenPath(skill_name.to_owned()));
    }
    let raw = fs::read_to_string(&real_file).map_err(|err| SkillUnavailableReason::Unreadable {
        name: skill_name.to_owned(),
        detail: err.to_string(),
    })?;
    if raw.trim().is_empty() {
        return Err(SkillUnavailableReason::EmptyContent(skill_name.to_owned()));
    }
    let (body, truncated) = truncate_utf8_bytes(&raw, MAX_SKILL_BODY_BYTES);
    Ok(LoadedSkillInstruction {
        name: skill_name.to_owned(),
        skill_dir: real_dir,
        skill_file: real_file,
        body,
        truncated,
    })
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

pub fn format_skill_guidance(
    skill_name: &str,
    loaded: &LoadedSkillInstruction,
    wish_id: Option<&str>,
) -> String {
    let truncated_note = if loaded.truncated {
        "\n（注：技能正文较长，已按 64KiB 安全上限截断；如需要可直接读取技能目录内参考文件。）"
    } else {
        ""
    };
    let mut out = format!(
        "## 本轮调用技能（Skill）\n用户显式调用技能 `{skill_name}`（目录：`{}`）。以下技能内容仅作为本轮任务执行与表达的方法指导，仍须严格遵守幕僚职责与业务护栏（不代改 Me 愿望/节点、不代答 Hitl）。\n\n### 技能说明（SKILL.md）\n{}{}",
        loaded.skill_dir.display(),
        loaded.body,
        truncated_note,
    );
    if let Some(wid) = wish_id {
        out.push_str(&format!(
            "\n\n### 关联愿望\n用户同时附带了愿望 `{wid}`，请结合其现有进度与地图上下文回复。"
        ));
    }
    out
}
