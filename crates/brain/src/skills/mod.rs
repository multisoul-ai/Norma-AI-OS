//! 幕僚斜杠技能发现、筛选、调用解析与安全正文加载（零 GPUI）。

pub mod discovery;
pub mod invocation;

pub use discovery::{
    default_global_skill_roots, default_global_skill_roots_with_env, discover_skills,
    filter_slash_candidates, project_skill_subdirs,
};
pub use invocation::{
    is_exact_clear_command, load_skill_instruction, parse_composer_submission, parse_slash_query,
};

use std::ops::Range;
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SkillScope {
    Project {
        area_id: String,
        project_name: String,
    },
    Global,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredSkill {
    pub name: String,
    pub description: String,
    pub skill_dir: PathBuf,
    pub skill_file: PathBuf,
    pub scope: SkillScope,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectSkillRoot {
    pub area_id: String,
    pub project_name: String,
    pub root: PathBuf,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SkillDiscoveryRoots {
    pub project_roots: Vec<ProjectSkillRoot>,
    pub global_roots: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlashQuery {
    pub query: String,
    pub replace_range: Range<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlashCandidate {
    ClearCommand,
    Skill(DiscoveredSkill),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadedSkillInstruction {
    pub name: String,
    pub skill_dir: PathBuf,
    pub skill_file: PathBuf,
    pub body: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SkillUnavailableReason {
    NotFound(String),
    MissingFile(String),
    Unreadable { name: String, detail: String },
    EmptyContent(String),
    ForbiddenPath(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ParsedComposerSubmission {
    ClearConversation,
    InvokeSkill {
        skill_name: String,
        user_prompt: String,
    },
    PlainMessage,
}
