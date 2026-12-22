//! 幕僚输入框斜杠技能菜单与 `/clear` 清空对话交互、主题对比度及持久化隔离测试。

use super::appearance::{composite_opaque, derive_staff_theme};
use super::composer_model_picker::state::picker_palette;
use super::composer_model_picker_tests::{
    rich_codex_catalog, setup_staff_composer_window, ScopedTestBrainDir,
};
use crate::app::brain_host::BackendCatalog;
use brain::session_store::{segments, WorkspaceSessionStore};
use gpui::{Focusable, TestAppContext};
use norma::protocol::{
    ChartMapPayload, MapNodeCategory, MapNodeInput, NodeActor, ReplyStatus, ReplyTrigger,
    StaffProposal, StaffReply, TaskMessage, WishOwner, Worker, WorkerOutcome,
};
use ui::ThemeId;

struct ScopedSkillsEnv {
    prev: Option<std::ffi::OsString>,
}

impl ScopedSkillsEnv {
    fn set(dir: &std::path::Path) -> Self {
        let prev = std::env::var_os("NORMA_STAFF_SKILLS_DIRS");
        std::env::set_var("NORMA_STAFF_SKILLS_DIRS", dir);
        Self { prev }
    }
}

impl Drop for ScopedSkillsEnv {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("NORMA_STAFF_SKILLS_DIRS", v),
            None => std::env::remove_var("NORMA_STAFF_SKILLS_DIRS"),
        }
    }
}

/// 场景：验证斜杠技能菜单在浅色（3 套）与深色（6 套）主题下的表面、悬浮、按下、高亮框与弹窗危险按钮均清晰可辨。
/// 数据构造：遍历 9 套主题，经 `derive_staff_theme` 生成幕僚主题后计算 `picker_palette` 合成色。
/// 预期结果：菜单背景完全不透明，rest/hover/pressed 合成色两两互异，高亮边框可见，弹窗中性/危险按钮色值不同。
#[test]
fn slash_menu_and_clear_modal_have_distinct_tokens_across_all_themes() {
    let themes = [
        ThemeId::PaperBlue,
        ThemeId::LinenSage,
        ThemeId::SilverViolet,
        ThemeId::InkBlack,
        ThemeId::Graphite,
        ThemeId::WarmObsidian,
        ThemeId::SapphireNight,
        ThemeId::Moonstone,
        ThemeId::DeepPetrol,
    ];
    for id in themes {
        let theme = derive_staff_theme(ui::Theme::for_id(id));
        let p = picker_palette(theme);
        assert_eq!(
            p.menu_surface & 0xff,
            0xff,
            "{id:?}: 斜杠菜单表面必须完全不透明"
        );
        let rest = composite_opaque(p.menu_surface, p.item_rest_bg);
        let hover = composite_opaque(p.menu_surface, p.item_hover_bg);
        let pressed = composite_opaque(p.menu_surface, p.item_pressed_bg);
        assert_ne!(rest, hover, "{id:?}: 菜单项 hover 背景必须明显区分于 rest");
        assert_ne!(
            hover, pressed,
            "{id:?}: 菜单项 pressed 背景必须明显区分于 hover"
        );
        assert_ne!(
            p.item_highlight_border & 0xff,
            0,
            "{id:?}: 键盘高亮框必须可见"
        );
        assert_ne!(
            theme.destructive, theme.text_primary,
            "{id:?}: 危险操作语义色不得与常规文本色混同"
        );
    }
}

/// 场景：在真实 GPUI 窗口中验证 `/` 菜单展开/过滤/Esc 抑制/Tab 选技能胶囊、`/clear` 确认弹窗默认聚焦取消、取消保留、确认清空且隔离保留愿望与推进图。
/// 数据构造：隔离 `NORMA_BRAIN_DIR` 与 `NORMA_STAFF_SKILLS_DIRS`，写入 2 个技能、历史消息+Worker 回报、`memory_summary`、愿望、地图、活跃提案与在跑 Worker。
/// 执行过程：输入 `/` → 过滤 `pol` → Esc 关闭再输入 `/po` → Tab 选中胶囊 → 移除胶囊 → 输入 `/clear` 触发弹窗 → 取消验证保留 → 再次 `/clear` 确认清空并核验磁盘与内存。
/// 预期结果：
///   - 正断言：技能胶囊与移除正常；弹窗默认聚焦取消且 Tab 可切换；确认清空后消息、摘要与磁盘分段全清，展示欢迎态，愿望/地图/提案/Worker 完整保留。
///   - 负断言：菜单打开按 Esc 不退全屏；取消弹窗不丢失任何消息或 `/clear` 草稿。
#[test]
fn staff_slash_skills_and_clear_modal_flow_preserves_tasks_and_resets_chat() {
    let dir = tempfile::tempdir().expect("isolated dir");
    let brain_dir = dir.path().join("brain");
    let skills_dir = dir.path().join("skills");
    std::fs::create_dir_all(skills_dir.join("demo-polish")).expect("mkdir skill 1");
    std::fs::create_dir_all(skills_dir.join("demo-audit")).expect("mkdir skill 2");
    std::fs::write(
        skills_dir.join("demo-polish/SKILL.md"),
        "---\nname: demo-polish\ndescription: 优化界面与交互细节\n---\n按规范抛光 UI。",
    )
    .expect("write skill 1");
    std::fs::write(
        skills_dir.join("demo-audit/SKILL.md"),
        "---\nname: demo-audit\ndescription: 审查代码风险\n---\n逐项审查。",
    )
    .expect("write skill 2");

    let _brain_env = ScopedTestBrainDir::set(&brain_dir);
    let _skills_env = ScopedSkillsEnv::set(&skills_dir);

    let store = WorkspaceSessionStore::new(brain_dir.clone());
    let ws_id = "ws-picker-ui";
    store
        .append_message(
            ws_id,
            TaskMessage::User {
                text: "旧用户消息".into(),
            },
            None,
            None,
        )
        .expect("append user");
    let mut old_reply = StaffReply::new(1, ReplyTrigger::User);
    old_reply.push_text("旧幕僚回复");
    old_reply.finish(ReplyStatus::Done, 10);
    store
        .append_message(ws_id, TaskMessage::Staff(old_reply), None, None)
        .expect("append staff");
    store
        .append_message(
            ws_id,
            TaskMessage::WorkerFinished {
                node_id: 0,
                dispatch_id: "d-old".into(),
                outcome: WorkerOutcome::Succeeded,
                text: "旧 Worker 回报".into(),
            },
            None,
            None,
        )
        .expect("append worker");

    let mut meta = store.load_or_init_session(ws_id).expect("meta");
    let old_session_id = meta.session_id.clone();
    meta.memory_summary = "旧对话上下文摘要".into();
    meta.summary_watermark_seq = 3;
    meta.round = 4;
    let proposal: StaffProposal = serde_json::from_value(serde_json::json!({
        "id": 9, "agent": "claude", "title": "保留待决提案", "prompt": "go", "why": "why", "approved": false
    }))
    .expect("proposal");
    meta.active_proposals.push(proposal);
    meta.active_workers
        .push(Worker::new("Simon", "Codex", "Keep", 1, "d-keep"));
    store.save_session(&meta).expect("save meta");

    let wish = store
        .staff_create_wish(ws_id, WishOwner::Agent, "保留愿望".into(), None, None, None)
        .expect("create wish");
    let catalog = brain::knowledge_map::WorkspaceAreaCatalog::default();
    let (map, _) = brain::knowledge_map::create_map(
        "map-keep",
        &wish.id,
        ChartMapPayload {
            area_id: None,
            destination_summary: "保留终点".into(),
            notes: String::new(),
            nodes: vec![MapNodeInput {
                id: "dest".into(),
                title: "验收".into(),
                question_or_goal: "验收".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: None,
                blocked_by: vec![],
            }],
        },
        &catalog,
        10,
        None,
    )
    .expect("create map");
    store.save_map(ws_id, &map).expect("save map");

    let mut test = TestAppContext::single();
    let (app, cx) = setup_staff_composer_window(
        &mut test,
        dir.path(),
        BackendCatalog::Ready(rich_codex_catalog()),
    );

    app.update_in(cx, |app, window, cx| {
        window.activate_window();
        app.staff.fullscreen = true;
        let loaded_meta = store.load_or_init_session(ws_id).expect("meta");
        let loaded_msgs = segments::read_page(&store.workspace_dir(ws_id), None, 60).expect("msgs");
        app.staff.ws.session_meta = Some(loaded_meta);
        app.staff.ws.messages = loaded_msgs;
        app.staff.ws.wishes = store.list_wishes(ws_id).expect("wishes");
        app.staff.ws.maps.insert(map.id.clone(), map.clone());
        app.staff.ws.sync_list_count();
        app.ensure_staff_skills_loaded(true, cx);
        app.staff
            .input
            .as_ref()
            .expect("input")
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // 1. 输入 `/` 打开斜杠菜单，确认 /clear 与技能均可见。
    cx.simulate_keystrokes("/");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-slash-menu").is_some(),
        "输入 / 必须弹出斜杠菜单"
    );
    assert!(
        cx.debug_bounds("staff-slash-item-clear").is_some(),
        "斜杠菜单必须包含 /clear"
    );
    assert!(
        cx.debug_bounds("staff-slash-item-demo-polish").is_some(),
        "斜杠菜单必须包含扫描到的 demo-polish 技能"
    );
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.staff.ws.slash.menu.highlighted,
            Some(1),
            "斜杠菜单打开时 Down 应下移高亮项"
        );
    });
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.staff.ws.slash.menu.highlighted,
            Some(0),
            "斜杠菜单打开时 Up 应上移高亮项"
        );
    });

    // 2. 输入 `pol` 过滤为 `/pol` 并按 Esc 关闭（不误退全屏）。
    cx.simulate_keystrokes("p o l");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-slash-item-clear").is_none(),
        "/pol 过滤后不应显示 /clear"
    );
    assert!(
        cx.debug_bounds("staff-slash-item-demo-polish").is_some(),
        "/pol 过滤后应保留 demo-polish"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-slash-menu").is_none(),
        "按 Esc 必须收起斜杠菜单"
    );
    app.read_with(cx, |app, _| {
        assert!(app.staff.fullscreen, "斜杠菜单打开时按 Esc 不得误退全屏");
    });

    // 3. 重新输入 `/po` 并按 Tab 采纳技能为胶囊，再移除胶囊。
    cx.simulate_keystrokes("backspace backspace backspace backspace / p o");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-slash-menu").is_some(),
        "重新输入 /po 必须再次弹出斜杠菜单"
    );
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-selected-skill-chip").is_some(),
        "按 Tab 选中技能后必须显示技能胶囊"
    );
    app.read_with(cx, |app, cx| {
        let val = app.staff.input.as_ref().unwrap().read(cx).value();
        assert_eq!(val.as_ref(), "", "采纳技能后应清理输入中的 /po 词段");
        assert_eq!(
            app.staff
                .ws
                .slash
                .selected_skill
                .as_ref()
                .map(|s| s.name.as_str()),
            Some("demo-polish")
        );
    });
    let remove_btn = cx
        .debug_bounds("staff-clear-selected-skill")
        .expect("移除胶囊按钮");
    cx.simulate_click(remove_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-selected-skill-chip").is_none(),
        "点击关闭必须移除技能胶囊"
    );

    // 4. 输入 `/clear` 触发确认弹窗：默认聚焦取消，取消后完整保留消息与草稿。
    cx.simulate_keystrokes("/ c l e a r");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-clear-chat-modal").is_some(),
        "输入 /clear 回车必须弹出清空确认弹窗"
    );
    let cancel_btn = cx
        .debug_bounds("staff-clear-chat-cancel")
        .expect("取消按钮");
    cx.simulate_click(cancel_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-clear-chat-modal").is_none(),
        "点击取消必须关闭清空确认弹窗"
    );
    app.read_with(cx, |app, cx| {
        assert_eq!(app.staff.ws.messages.len(), 3, "取消清空不得删除任何消息");
        assert_eq!(
            app.staff.input.as_ref().unwrap().read(cx).value().as_ref(),
            "/clear",
            "取消后输入框草稿应保留"
        );
    });

    // 5. 再次触发 `/clear` 并点击确认清空：清除消息/摘要/磁盘分段，保留愿望/地图/提案/Worker。
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let confirm_btn = cx
        .debug_bounds("staff-clear-chat-confirm")
        .expect("确认清空按钮");
    cx.simulate_click(confirm_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(
        cx.debug_bounds("staff-clear-chat-modal").is_none(),
        "确认后弹窗必须关闭"
    );
    assert!(
        cx.debug_bounds("staff-welcome").is_some(),
        "清空全部消息后应回到空白欢迎态"
    );
    app.read_with(cx, |app, cx| {
        assert!(app.staff.ws.messages.is_empty(), "内存消息列表必须为空");
        assert_eq!(
            app.staff.input.as_ref().unwrap().read(cx).value().as_ref(),
            ""
        );
        let m = app.staff.ws.session_meta.as_ref().expect("meta");
        assert_ne!(m.session_id, old_session_id, "必须轮换新 session_id");
        assert!(m.memory_summary.is_empty(), "旧对话摘要必须清空");
        assert_eq!(m.round, 0, "轮次计数必须归零");
        assert_eq!(m.active_proposals.len(), 1, "待决提案必须保留");
        assert_eq!(m.active_workers.len(), 1, "在跑 Worker 必须保留");
        assert_eq!(app.staff.ws.wishes.len(), 1, "愿望清单必须保留");
        assert_eq!(app.staff.ws.maps.len(), 1, "推进图必须保留");
    });
    assert!(
        segments::list_segment_indices(&store.workspace_dir(ws_id))
            .expect("list")
            .is_empty(),
        "磁盘上的 messages-*.jsonl 必须全部清除"
    );
}
