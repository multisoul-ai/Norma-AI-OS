use super::*;
use canvas::{AgentProfile, SplitDirection};

/// 场景：目录顺序与 1..9 快捷键槽位严格对应，且覆盖 Terminal + 全部 11 种智能体。
/// 数据构造：读取 ordered_catalog()，并依次检查 1..=9 的 digit_slot 与 from_digit 映射。
/// 执行过程：比对目录长度、前 9 项槽位、后 3 项无槽位智能体，以及越界数字 0/10。
/// 预期结果：
///   - 正断言：共 12 项；1=Terminal，2=Claude，3=Codex，4..9 依次匹配；ZCode/InfCode/Antigravity 在后且无槽位。
///   - 负断言：0 与 10 返回 None，目录不含重复项。
#[test]
fn catalog_order_matches_cmd_digit_slots_and_covers_all_agents() {
    let catalog = SplitCardKind::ordered_catalog();
    assert_eq!(catalog.len(), 12, "目录应包含 1 个终端与 11 个智能体");
    let expected_digits = [
        (1, SplitCardKind::Terminal),
        (2, SplitCardKind::Agent(AgentProfile::Claude)),
        (3, SplitCardKind::Agent(AgentProfile::Codex)),
        (4, SplitCardKind::Agent(AgentProfile::Cursor)),
        (5, SplitCardKind::Agent(AgentProfile::OpenCode)),
        (6, SplitCardKind::Agent(AgentProfile::Grok)),
        (7, SplitCardKind::Agent(AgentProfile::Kimi)),
        (8, SplitCardKind::Agent(AgentProfile::Pi)),
        (9, SplitCardKind::Agent(AgentProfile::Hermes)),
    ];
    for (idx, (slot, kind)) in expected_digits.into_iter().enumerate() {
        assert_eq!(catalog[idx], kind, "目录第 {idx} 项应匹配槽位 {slot}");
        assert_eq!(
            kind.digit_slot(),
            Some(slot),
            "{kind:?} 的数字槽位应为 {slot}"
        );
        assert_eq!(
            SplitCardKind::from_digit(slot),
            Some(kind),
            "槽位 {slot} 应反查到 {kind:?}"
        );
    }
    assert_eq!(
        &catalog[9..],
        &[
            SplitCardKind::Agent(AgentProfile::ZCode),
            SplitCardKind::Agent(AgentProfile::InfCode),
            SplitCardKind::Agent(AgentProfile::Antigravity),
        ],
        "无数字快捷键的智能体应排在 1..9 之后"
    );
    for unnumbered in &catalog[9..] {
        assert_eq!(
            unnumbered.digit_slot(),
            None,
            "{unnumbered:?} 不应分配默认数字槽位"
        );
    }
    assert_eq!(SplitCardKind::from_digit(0), None, "0 不应映射到任何卡片");
    assert_eq!(
        SplitCardKind::from_digit(10),
        None,
        "10 超出范围应返回 None"
    );
}

/// 场景：选中目标卡片触发向右分屏，再按数字 2 选 Claude Code；下次触发分屏默认高亮上次使用的 Claude Code，
/// 连按同方向键或回车即可快速复用，同时支持中途切换为向下分屏与 Esc 取消。
/// 数据构造：target=7，左右与上下均满足最小尺寸（can_right=true, can_down=true）。
/// 执行过程：
///   1. trigger_direction(Right) → 断言进入待分屏态，默认选中 Terminal（索引 0）。
///   2. select_digit(2) → 断言确认 Claude Code + SplitRequest(7, Right) 并关闭待分屏态。
///   3. 再次 trigger_direction(Down) → 断言默认高亮切换到 Claude Code（索引 1）。
///   4. 再次 trigger_direction(Right) → 断言原地切回 Right 而非关闭。
///   5. 再按一次 trigger_direction(Right) → 断言同方向连按直接确认当前高亮的 Claude Code。
///   6. 打开后 cancel() → 断言退出待分屏态且保留 last_kind。
///
/// 预期结果：
///   - 正断言：状态流转、分屏目标、方向翻转与上次类型记忆完全一致。
///   - 负断言：切方向不会误触发创建；取消不会清空 last_kind。
#[test]
fn split_flow_handles_digit_pick_direction_switch_repeat_confirm_and_cancel() {
    let mut state = SplitFlowState::default();
    let both = SplitAvailability {
        can_right: true,
        can_down: true,
    };

    let open = state.trigger_direction(SplitDirection::Right, Some(7), 1, both);
    assert_eq!(open, SplitFlowOutcome::Opened, "首次触发应打开待分屏态");
    assert!(state.is_open(), "打开后 is_open 应为 true");
    assert_eq!(
        state.highlighted_kind(),
        Some(SplitCardKind::Terminal),
        "首次无历史记录时默认高亮应为 Terminal"
    );

    let pick = state.select_digit(2);
    assert_eq!(
        pick,
        SplitFlowOutcome::Confirm {
            kind: SplitCardKind::Agent(AgentProfile::Claude),
            split: Some(SplitRequest {
                target: 7,
                direction: SplitDirection::Right,
            }),
        },
        "按数字 2 应确认在节点 7 右侧创建 Claude Code"
    );
    assert!(!state.is_open(), "确认创建后应关闭待分屏态");
    assert_eq!(
        state.last_kind(),
        SplitCardKind::Agent(AgentProfile::Claude),
        "确认后应记住上次类型为 Claude Code"
    );

    let reopen = state.trigger_direction(SplitDirection::Down, Some(9), 2, both);
    assert_eq!(reopen, SplitFlowOutcome::Opened, "再次触发应重新打开");
    assert_eq!(
        state.highlighted_kind(),
        Some(SplitCardKind::Agent(AgentProfile::Claude)),
        "再次打开时应默认高亮上次使用的 Claude Code"
    );

    let switched = state.trigger_direction(SplitDirection::Right, Some(9), 2, both);
    assert_eq!(
        switched,
        SplitFlowOutcome::DirectionSwitched(SplitDirection::Right),
        "在待分屏态按另一方向键应原地切换方向"
    );
    assert!(state.is_open(), "切换方向不应关闭待分屏态");

    let repeat_confirm = state.trigger_direction(SplitDirection::Right, Some(9), 2, both);
    assert_eq!(
        repeat_confirm,
        SplitFlowOutcome::Confirm {
            kind: SplitCardKind::Agent(AgentProfile::Claude),
            split: Some(SplitRequest {
                target: 9,
                direction: SplitDirection::Right,
            }),
        },
        "同方向再次按键应立即确认当前高亮类型"
    );

    assert_eq!(
        state.trigger_direction(SplitDirection::Down, Some(9), 2, both),
        SplitFlowOutcome::Opened,
        "打开用于测试取消"
    );
    assert_eq!(
        state.cancel(),
        SplitFlowOutcome::Cancelled,
        "取消应返回 Cancelled"
    );
    assert!(!state.is_open(), "取消后待分屏态应关闭");
    assert_eq!(
        state.last_kind(),
        SplitCardKind::Agent(AgentProfile::Claude),
        "取消不应清除已记忆的上次类型"
    );
}

/// 场景：键入过滤文本（如 agy / opencode）能定位无数字快捷键或后排智能体，并支持上下移动与退格清空。
/// 数据构造：节点 3 可双向分屏，连续输入 'a', 'g', 'y'。
/// 执行过程：打开分屏态 → 输入 agy → 校验过滤结果仅剩 Antigravity → 确认；再测试退格恢复全部 12 项与循环上下移动。
/// 预期结果：
///   - 正断言：输入 agy 后仅匹配 Antigravity 且回车直接确认；退格清空后恢复 12 项。
///   - 负断言：不匹配的查询（如 zzz）过滤为空且 confirm_selected 返回 Ignored，不会错误创建。
#[test]
fn split_flow_filters_by_query_and_cycles_selection() {
    let mut state = SplitFlowState::default();
    let both = SplitAvailability {
        can_right: true,
        can_down: true,
    };
    state.trigger_direction(SplitDirection::Right, Some(3), 1, both);

    for ch in ['a', 'g', 'y'] {
        assert_eq!(
            state.push_query_char(ch),
            SplitFlowOutcome::QueryUpdated,
            "键入过滤字符 {ch} 应更新查询"
        );
    }
    assert_eq!(
        state.filtered_items(),
        vec![SplitCardKind::Agent(AgentProfile::Antigravity)],
        "输入 agy 应精确命中 Antigravity"
    );
    assert_eq!(
        state.confirm_selected(),
        SplitFlowOutcome::Confirm {
            kind: SplitCardKind::Agent(AgentProfile::Antigravity),
            split: Some(SplitRequest {
                target: 3,
                direction: SplitDirection::Right,
            }),
        },
        "回车应确认过滤后的 Antigravity"
    );

    state.trigger_direction(SplitDirection::Down, Some(3), 1, both);
    for ch in ['z', 'z', 'z'] {
        state.push_query_char(ch);
    }
    assert!(state.filtered_items().is_empty(), "无效关键词应过滤为空");
    assert_eq!(
        state.confirm_selected(),
        SplitFlowOutcome::Ignored,
        "空结果时确认应被忽略，不得误建卡片"
    );
    for _ in 0..3 {
        state.pop_query_char();
    }
    assert_eq!(
        state.filtered_items().len(),
        12,
        "退格清空查询后应恢复全部 12 项"
    );

    assert_eq!(
        state.move_selection(-1),
        SplitFlowOutcome::SelectionMoved,
        "在索引 0 向上移动应循环到末尾"
    );
    assert_eq!(
        state.highlighted_kind(),
        Some(SplitCardKind::Agent(AgentProfile::Antigravity)),
        "索引 0 向上循环应选中最后一项 Antigravity"
    );
}

/// 场景：边界条件——空画布新建首卡、多卡未选中拒绝、单方向空间不足阻塞但可切方向、双方向不足直接拒绝。
/// 数据构造：分别构造 visible_count=0、target=None+visible_count=2、仅 can_down=true、以及双 false。
/// 执行过程：依次触发 trigger_direction 并验证返回结果与状态。
/// 预期结果：
///   - 正断言：空画布进入 FirstCard 模式且确认时 split=None；多卡无选中返回 SelectCardFirst；
///     单方向不足时保持打开并在确认时返回 BlockedBySize(Some(Down))，切 Down 后可成功确认；双方向不足返回 TooSmall。
///   - 负断言：空间不足方向不得产生 Confirm；Rejected 场景不得打开待分屏态。
#[test]
fn split_flow_enforces_empty_canvas_selection_and_size_guards() {
    let mut state = SplitFlowState::default();
    let none = SplitAvailability {
        can_right: false,
        can_down: false,
    };

    assert_eq!(
        state.trigger_direction(SplitDirection::Right, None, 0, none),
        SplitFlowOutcome::Opened,
        "空画布触发分屏快捷键应进入新建首卡模式"
    );
    assert_eq!(
        state.select_digit(3),
        SplitFlowOutcome::Confirm {
            kind: SplitCardKind::Agent(AgentProfile::Codex),
            split: None,
        },
        "空画布确认后 split 应为 None（直接作为首张卡片创建）"
    );

    assert_eq!(
        state.trigger_direction(SplitDirection::Right, None, 2, none),
        SplitFlowOutcome::Rejected(SplitRejection::SelectCardFirst),
        "多张卡片但未聚焦/单选时应提示先选择卡片"
    );
    assert!(!state.is_open(), "被拒绝后不应打开待分屏态");

    assert_eq!(
        state.trigger_direction(SplitDirection::Right, Some(4), 1, none),
        SplitFlowOutcome::Rejected(SplitRejection::TooSmall),
        "左右和上下均不满足最小尺寸时应直接拒绝"
    );
    assert!(!state.is_open(), "双方向过小时不应打开待分屏态");

    let down_only = SplitAvailability {
        can_right: false,
        can_down: true,
    };
    assert_eq!(
        state.trigger_direction(SplitDirection::Right, Some(4), 1, down_only),
        SplitFlowOutcome::Opened,
        "仅另一方向可行时应打开浮层允许切换方向"
    );
    assert_eq!(
        state.select_digit(2),
        SplitFlowOutcome::BlockedBySize {
            alternate: Some(SplitDirection::Down),
        },
        "在不可行方向确认应被阻断并提示可切换为 Down"
    );
    assert!(state.is_open(), "方向被阻断时浮层应保持打开便于切换方向");

    assert_eq!(
        state.trigger_direction(SplitDirection::Down, Some(4), 1, down_only),
        SplitFlowOutcome::DirectionSwitched(SplitDirection::Down),
        "切换到可行的 Down 方向应成功"
    );
    assert_eq!(
        state.select_digit(2),
        SplitFlowOutcome::Confirm {
            kind: SplitCardKind::Agent(AgentProfile::Claude),
            split: Some(SplitRequest {
                target: 4,
                direction: SplitDirection::Down,
            }),
        },
        "切到可行方向后确认应返回正确的 Down 分屏请求"
    );
}
