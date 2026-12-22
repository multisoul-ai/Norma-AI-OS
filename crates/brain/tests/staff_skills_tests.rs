//! 幕僚斜杠技能发现、筛选、解析、安全加载与 `/clear` 触发判定测试。

use brain::skills::{
    default_global_skill_roots, discover_skills, filter_slash_candidates, is_exact_clear_command,
    load_skill_instruction, parse_composer_submission, parse_slash_query, project_skill_subdirs,
    ParsedComposerSubmission, ProjectSkillRoot, SkillDiscoveryRoots, SkillScope,
    SkillUnavailableReason, SlashCandidate,
};
use std::path::Path;
use tempfile::tempdir;

fn write_skill(root: &Path, dir_name: &str, content: &str) -> std::path::PathBuf {
    let skill_dir = root.join(dir_name);
    std::fs::create_dir_all(&skill_dir).expect("创建技能目录");
    let file = skill_dir.join("SKILL.md");
    std::fs::write(&file, content).expect("写入 SKILL.md");
    file
}

/// 场景：发现项目级与全局级技能，跳过 `norma-brain` 托管技能与悬空符号链接，支持多种 frontmatter 描述格式并按优先级去重。
/// 数据构造：项目 A（preferred）、项目 B 与全局目录各放置同名或独立技能，含单行/引号/块标量描述、无 frontmatter 回退正文、托管 `norma-brain` 与悬空软链。
/// 执行过程：调用 `discover_skills` 与 `filter_slash_candidates`。
/// 预期结果：
///   - 正断言：同名技能保留优先级更高的项目 A 版本；多格式描述均正确解析；`/clear` 在空查询和 `clear`/`清空` 查询中返回，按匹配度排序。
///   - 负断言：`norma-brain`、悬空软链与位于 `brain_state_root` 内的目录不得出现在结果中。
#[test]
fn discover_and_filter_skills_respects_priority_frontmatter_and_exclusions() {
    let tmp = tempdir().expect("tempdir");
    let proj_a = tmp.path().join("proj-a");
    let proj_b = tmp.path().join("proj-b");
    let global = tmp.path().join("global-skills");
    let brain_root = tmp.path().join("brain-state");
    std::fs::create_dir_all(proj_a.join(".agents/skills")).expect("mkdir proj_a");
    std::fs::create_dir_all(proj_b.join(".claude/skills")).expect("mkdir proj_b");
    std::fs::create_dir_all(&global).expect("mkdir global");
    std::fs::create_dir_all(brain_root.join("skills")).expect("mkdir brain_root");

    write_skill(
        &proj_a.join(".agents/skills"),
        "polish",
        "---\nname: polish\ndescription: \"项目A抛光技能\"\n---\n# Polish\n正文内容",
    );
    write_skill(
        &proj_b.join(".claude/skills"),
        "polish",
        "---\nname: polish\ndescription: 项目B同名技能\n---\n不应覆盖项目A",
    );
    write_skill(
        &proj_b.join(".claude/skills"),
        "audit",
        "---\nname: audit\ndescription: >\n  审查代码质量\n  与回归风险\n---\n正文",
    );
    write_skill(
        &global,
        "fallback-desc",
        "# 标题\n\n这是来自正文首段的技能描述，没有 frontmatter。",
    );
    write_skill(
        &global,
        "norma-brain",
        "---\nname: norma-brain\ndescription: internal\n---\n# norma-brain-managed\n不应暴露",
    );
    write_skill(
        &brain_root.join("skills"),
        "secret-brain",
        "---\nname: secret-brain\ndescription: 禁止扫描 brain 状态目录\n---\nsecret",
    );
    #[cfg(unix)]
    {
        let broken_dir = global.join("broken-link");
        std::fs::create_dir_all(&broken_dir).expect("mkdir broken");
        std::os::unix::fs::symlink(
            tmp.path().join("missing/SKILL.md"),
            broken_dir.join("SKILL.md"),
        )
        .expect("symlink");
    }

    let mut global_roots = vec![global.clone(), brain_root.join("skills")];
    global_roots.extend(project_skill_subdirs(&proj_a).into_iter().take(0));
    let roots = SkillDiscoveryRoots {
        project_roots: vec![
            ProjectSkillRoot {
                area_id: "area-b".into(),
                project_name: "ProjB".into(),
                root: proj_b.clone(),
            },
            ProjectSkillRoot {
                area_id: "area-a".into(),
                project_name: "ProjA".into(),
                root: proj_a.clone(),
            },
        ],
        global_roots,
    };

    let skills = discover_skills(&roots, Some("area-a"), Some(&brain_root));
    assert_eq!(skills.len(), 3, "应发现 3 个有效去重技能，实际：{skills:?}");
    let polish = skills.iter().find(|s| s.name == "polish").expect("polish");
    assert_eq!(
        polish.scope,
        SkillScope::Project {
            area_id: "area-a".into(),
            project_name: "ProjA".into(),
        },
        "同名技能必须保留 preferred_area_id 对应的项目 A 版本"
    );
    assert_eq!(polish.description, "项目A抛光技能", "应去除 YAML 引号");
    let audit = skills.iter().find(|s| s.name == "audit").expect("audit");
    assert_eq!(
        audit.description, "审查代码质量 与回归风险",
        "应解析 > 折叠块标量描述"
    );
    let fb = skills
        .iter()
        .find(|s| s.name == "fallback-desc")
        .expect("fallback-desc");
    assert!(
        fb.description.contains("来自正文首段的技能描述"),
        "无 frontmatter 时应回退正文首段：{}",
        fb.description
    );
    assert!(
        skills.iter().all(|s| s.name != "norma-brain"),
        "内部托管 norma-brain 不得暴露到幕僚技能列表"
    );
    assert!(
        skills.iter().all(|s| s.name != "secret-brain"),
        "brain_state_root 内目录不得被扫描"
    );

    let all = filter_slash_candidates(&skills, "");
    assert!(
        matches!(all.first(), Some(SlashCandidate::ClearCommand)),
        "空查询首项应提供 /clear 命令"
    );
    let clear_zh = filter_slash_candidates(&skills, "清空");
    assert!(
        clear_zh
            .iter()
            .any(|c| matches!(c, SlashCandidate::ClearCommand)),
        "输入中文“清空”也应匹配 /clear 命令"
    );
    let audit_hits = filter_slash_candidates(&skills, "au");
    assert!(
        audit_hits
            .iter()
            .any(|c| matches!(c, SlashCandidate::Skill(s) if s.name == "audit")),
        "前缀 au 应匹配 audit 技能"
    );
    assert!(
        !audit_hits
            .iter()
            .any(|c| matches!(c, SlashCandidate::ClearCommand)),
        "au 不应匹配 /clear 命令"
    );
}

/// 场景：验证环境变量 `NORMA_STAFF_SKILLS_DIRS` 覆盖默认全局技能目录，避免测试污染或读到真实用户目录。
/// 数据构造：两个临时全局目录通过冒号拼接；不传安装路径。
/// 执行过程：在隔离变量下调用 `default_global_skill_roots`。
/// 预期结果：仅返回环境变量指定的存在/合法目录，不包含真实 `$HOME/.agents/skills`。
#[test]
fn global_roots_honor_env_override_for_isolation() {
    let tmp = tempdir().expect("tempdir");
    let d1 = tmp.path().join("s1");
    let d2 = tmp.path().join("s2");
    let joined = format!("{}:{}", d1.display(), d2.display());
    let fake_home = tmp.path().join("home");
    let roots =
        brain::skills::default_global_skill_roots_with_env(&fake_home, None, Some(joined.as_str()));
    assert_eq!(roots, vec![d1, d2], "设置覆盖环境变量时必须仅使用指定目录");
    assert!(
        !roots.iter().any(|p| p.starts_with(&fake_home)),
        "覆盖模式下不得混入默认 home 目录"
    );
    let defaults = default_global_skill_roots(&fake_home, None);
    assert!(
        defaults.contains(&fake_home.join(".agents/skills")),
        "未设置覆盖变量时应包含默认 .agents/skills"
    );
}

/// 场景：斜杠弹出查询、整条 `/clear` 本地触发边界，以及直接提交 `/skill prompt` 或路径消息的区分。
/// 数据构造：涵盖 `/`、`/pol`、`/Users/alan/a.rs`、`请执行 /clear`、`/clear`、`   /clear   `、带图 `/clear`、已选技能胶囊场景。
/// 执行过程：分别调用 `parse_slash_query`、`is_exact_clear_command` 与 `parse_composer_submission`。
/// 预期结果：仅行首合法斜杠词弹出菜单；仅整条无图无胶囊 `/clear` 触发清空；`/Users/alan/a.rs` 与句子中间斜杠按普通文本处理。
#[test]
fn slash_query_clear_trigger_and_submission_parsing() {
    assert_eq!(
        parse_slash_query("/", 1).map(|q| (q.query, q.replace_range)),
        Some((String::new(), 0..1)),
        "单独 / 应弹出菜单并覆盖 0..1"
    );
    assert_eq!(
        parse_slash_query("/pol", 4).map(|q| (q.query, q.replace_range)),
        Some(("pol".into(), 0..4)),
        "/pol 应返回查询词 pol"
    );
    assert!(
        parse_slash_query("/pol hello", 10).is_none(),
        "键入空格进入正文后应自动收起斜杠菜单"
    );
    assert!(
        parse_slash_query("/Users/alan", 11).is_none(),
        "绝对文件路径含第二个 / 不应触发技能菜单"
    );
    assert!(
        parse_slash_query("hello /pol", 10).is_none(),
        "非行首斜杠不触发菜单"
    );

    assert!(
        is_exact_clear_command("/clear", false, false),
        "整条 /clear 应触发"
    );
    assert!(
        is_exact_clear_command("  /clear\n", false, false),
        "仅含首尾空白的 /clear 仍视为整条 /clear"
    );
    assert!(
        !is_exact_clear_command("/clear now", false, false),
        "带附加文字的 /clear 不触发本地清空"
    );
    assert!(
        !is_exact_clear_command("请帮我 /clear 一下", false, false),
        "句子中的 /clear 不触发本地清空"
    );
    assert!(
        !is_exact_clear_command("/clear", true, false),
        "附带图片时不触发本地清空"
    );
    assert!(
        !is_exact_clear_command("/clear", false, true),
        "已选技能胶囊时不把 /clear 当作清空命令"
    );

    assert_eq!(
        parse_composer_submission("/clear", false, None),
        ParsedComposerSubmission::ClearConversation
    );
    assert_eq!(
        parse_composer_submission("/clear now", false, None),
        ParsedComposerSubmission::PlainMessage,
        "带额外文字的 /clear 按普通消息发送，不得误判为不存在的 clear 技能"
    );
    assert_eq!(
        parse_composer_submission("/clear", true, None),
        ParsedComposerSubmission::PlainMessage,
        "带图片附件的 /clear 不触发清空也不误判为 clear 技能"
    );
    assert_eq!(
        parse_composer_submission("/polish 优化按钮对比度", false, None),
        ParsedComposerSubmission::InvokeSkill {
            skill_name: "polish".into(),
            user_prompt: "优化按钮对比度".into(),
        }
    );
    assert_eq!(
        parse_composer_submission("帮我检查这个按钮", false, Some("polish")),
        ParsedComposerSubmission::InvokeSkill {
            skill_name: "polish".into(),
            user_prompt: "帮我检查这个按钮".into(),
        }
    );
    assert_eq!(
        parse_composer_submission("/Users/alan/norma/lib.rs 看下这个文件", false, None),
        ParsedComposerSubmission::PlainMessage,
        "绝对路径不应被误判为技能调用"
    );
    assert_eq!(
        parse_composer_submission("说说 /polish 是什么", false, None),
        ParsedComposerSubmission::PlainMessage,
        "句中斜杠词按普通聊天处理"
    );
}

/// 场景：加载技能正文、截断超大文件，以及拦截缺失、空文件与 `brain_state_root` 越界文件。
/// 数据构造：有效 `SKILL.md`、空 `SKILL.md`、缺失路径、位于 `brain_state_root` 内的路径、> 64KiB 的 `SKILL.md`。
/// 执行过程：调用 `load_skill_instruction`。
/// 预期结果：有效技能正常加载；超限技能安全截断且 `truncated == true`；其余返回对应的 `SkillUnavailableReason`。
#[test]
fn load_skill_instruction_validates_existence_content_size_and_boundaries() {
    let tmp = tempdir().expect("tempdir");
    let brain_root = tmp.path().join("brain");
    std::fs::create_dir_all(&brain_root).expect("mkdir brain");
    let ok_file = write_skill(tmp.path(), "ok", "---\nname: ok\n---\n按步骤执行检查。");
    let loaded = load_skill_instruction("ok", &ok_file, Some(&brain_root)).expect("load ok");
    assert_eq!(loaded.name, "ok");
    assert!(!loaded.truncated);
    assert!(loaded.body.contains("按步骤执行检查"));

    let empty_file = write_skill(tmp.path(), "empty", "   \n\t  ");
    assert!(matches!(
        load_skill_instruction("empty", &empty_file, Some(&brain_root)),
        Err(SkillUnavailableReason::EmptyContent(_))
    ));

    let missing_file = tmp.path().join("gone/SKILL.md");
    assert!(matches!(
        load_skill_instruction("gone", &missing_file, Some(&brain_root)),
        Err(SkillUnavailableReason::MissingFile(_))
    ));

    let inside_brain = write_skill(&brain_root, "leak", "secret");
    assert!(matches!(
        load_skill_instruction("leak", &inside_brain, Some(&brain_root)),
        Err(SkillUnavailableReason::ForbiddenPath(_))
    ));

    let big_body = "测".repeat(30_000); // 90,000 bytes > 64 KiB
    let big_file = write_skill(tmp.path(), "big", &big_body);
    let big = load_skill_instruction("big", &big_file, Some(&brain_root)).expect("load big");
    assert!(big.truncated, "超过 64KiB 的技能正文必须标记截断");
    assert!(big.body.len() <= 64 * 1024, "截断后字节不得超过上限");
}

/// 场景：验证工作空间幕僚会释放 `MessageIntent::InvokeSkill` 并在完成回复后不泄漏给下一轮；`PendingWakeQueue::clear` 清空待发送输入与 Event 唤醒。
/// 数据构造：已调用 `demo-polish` 的用户消息、对应幕僚完成回复，以及下一轮普通用户消息；另构造含 Event 与排队消息的 `PendingWakeQueue`。
/// 执行过程：分别对第 1 轮与第 2 轮调用 `build_workspace_prompt`，再调用 `PendingWakeQueue::clear`。
/// 预期结果：第 1 轮 prompt 包含技能正文；第 2 轮普通对话不含技能正文；`clear()` 后 `queued_count() == 0` 且 `take_next(false) == None`。
#[test]
fn invoke_skill_guidance_applies_only_to_current_turn_and_wake_clear_resets() {
    use brain::lane::workspace_prompt::{
        build_workspace_prompt, PendingWakeQueue, WorkspacePromptInput,
    };
    use brain::session_store::segments::SessionMessageRecord;
    use brain::session_store::StaffSessionMeta;
    use norma::protocol::{MessageIntent, ReplyStatus, ReplyTrigger, StaffReply, TaskMessage};

    let meta = StaffSessionMeta {
        session_id: "sess-1".into(),
        desktop_workspace_id: "ws-1".into(),
        acp_session_id: None,
        memory_summary: String::new(),
        summary_watermark_seq: 0,
        prompt_cursor_seq: 0,
        last_message_seq: 2,
        segment_index: 0,
        round: 1,
        active_proposals: vec![],
        active_workers: vec![],
        active_questions: vec![],
        policy_overrides: vec![],
        updated_at_ms: 0,
    };
    let skill = brain::skills::LoadedSkillInstruction {
        name: "demo-polish".into(),
        skill_dir: Path::new("/tmp/skills/demo-polish").to_path_buf(),
        skill_file: Path::new("/tmp/skills/demo-polish/SKILL.md").to_path_buf(),
        body: "UNIQUE_SKILL_INSTRUCTION_BODY".into(),
        truncated: false,
    };
    let mut done_reply = StaffReply::new(1, ReplyTrigger::User);
    done_reply.push_text("已按技能处理。");
    done_reply.status = ReplyStatus::Done;
    let records = vec![
        SessionMessageRecord {
            seq: 1,
            at_ms: 10,
            message: TaskMessage::User {
                text: "/demo-polish 优化按钮".into(),
            },
            intent: Some(MessageIntent::InvokeSkill {
                skill_name: "demo-polish".into(),
                skill_path: "/tmp/skills/demo-polish/SKILL.md".into(),
                wish_id: None,
            }),
            area_id: None,
        },
        SessionMessageRecord {
            seq: 2,
            at_ms: 20,
            message: TaskMessage::Staff(done_reply),
            intent: None,
            area_id: None,
        },
        SessionMessageRecord {
            seq: 3,
            at_ms: 30,
            message: TaskMessage::User {
                text: "普通聊天问题".into(),
            },
            intent: None,
            area_id: None,
        },
    ];

    let (turn1, _) = build_workspace_prompt(
        &WorkspacePromptInput {
            meta: &meta,
            projects: &[],
            wishes: &[],
            maps: &[],
            focused_map_id: None,
            recent_records: &records[..1],
            invoked_skill: Some(&skill),
            norma_bin: Path::new("/bin/norma"),
        },
        None,
    );
    assert!(
        turn1.contains("UNIQUE_SKILL_INSTRUCTION_BODY"),
        "调用技能的当前轮必须注入技能指令正文"
    );

    let (turn2, _) = build_workspace_prompt(
        &WorkspacePromptInput {
            meta: &meta,
            projects: &[],
            wishes: &[],
            maps: &[],
            focused_map_id: None,
            recent_records: &records,
            invoked_skill: None,
            norma_bin: Path::new("/bin/norma"),
        },
        None,
    );
    assert!(
        !turn2.contains("UNIQUE_SKILL_INSTRUCTION_BODY"),
        "下一轮普通对话不得残留上一轮的技能指令"
    );
    assert!(turn2.contains("普通聊天问题"), "普通对话正文应正常保留");

    let mut q = PendingWakeQueue::default();
    q.record_wake(ReplyTrigger::Event);
    q.push_user_input("待发送".into());
    q.clear();
    assert_eq!(q.queued_count(), 0, "clear 后排队消息必须归零");
    assert_eq!(q.take_next(false), None, "clear 后后台 Event 唤醒也应清空");
}
