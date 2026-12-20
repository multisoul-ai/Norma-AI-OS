use super::*;

fn failed(agent: &str) -> BrainEventKind {
    BrainEventKind::AgentFinished {
        node_id: 0,
        dispatch_id: None,
        agent: agent.into(),
        outcome: Outcome::Failed,
        excerpt: "编译错误".into(),
        from_result: true,
    }
}

/// 幕僚任务派出的 Agent 正常完成，下一步归幕僚，主大脑不再被叫醒去提议。
///
/// 数据构造：Simon 的正常成功属于幕僚任务（owned=true），等过静默窗口。
/// 预期结果：没有任何动作；对照：同样的事件 owned=false 时窗口后产生一条动作。
#[test]
fn owned_quiet_finishes_do_not_wake_the_main_brain() {
    let now = t0();
    let later = now + Duration::from_secs(60);
    let mut owned = Router::new(RouterConfig::default(), now);
    owned.push_owned(finished("Simon"), now, true);
    assert!(owned.poll(later).is_empty(), "staff owns the next step");
    let mut plain = Router::new(RouterConfig::default(), now);
    plain.push_owned(finished("Simon"), now, false);
    assert_eq!(
        plain.poll(later).len(),
        1,
        "user-dispatched work still reaches the main brain"
    );
}

/// D17：幕僚任务派出的失败由工作空间幕僚单会话接管，`Lane::Main` 忽略 `staff_owned`，绝不抢答。
///
/// 数据构造：Simon 的失败属于幕僚任务（owned=true）；对照组不属于（owned=false）。
/// 预期结果：归幕僚的失败不唤醒主大脑；用户自建 Agent 的失败仍由主大脑播报并提议下一步。
#[test]
fn owned_failures_still_reach_the_user_without_next_step_duty() {
    let now = t0();
    let mut owned = Router::new(RouterConfig::default(), now);
    owned.push_owned(failed("Simon"), now, true);
    assert!(
        owned.poll(now).is_empty(),
        "D17：staff_owned 完成事件由幕僚单会话接管，不再唤醒 Lane::Main"
    );
    let mut plain = Router::new(RouterConfig::default(), now);
    plain.push_owned(failed("Simon"), now, false);
    assert!(
        plain.poll(now)[0].text.contains("下一步"),
        "用户画布自建 Agent 仍由主大脑处理"
    );
}

/// D17：同一窗口内既有幕僚 Worker 又有用户自建 Agent 失败时，两者彻底隔离：主大脑只收到用户自建 Agent，不串扰幕僚 Worker。
///
/// 数据构造：Simon（幕僚任务，owned=true）与 Kai（用户自建，owned=false）在同一窗口内失败。
/// 预期结果：主大脑只收到 Kai 的失败与下一步提示，正文不含 Simon。
#[test]
fn mixed_batches_keep_the_next_step_duty() {
    let now = t0();
    let mut router = Router::new(RouterConfig::default(), now);
    router.push_owned(failed("Simon"), now, true);
    router.push_owned(failed("Kai"), now, false);
    let actions = router.poll(now);
    assert_eq!(actions.len(), 1, "主大脑只为 unowned 的 Kai 产出 1 条动作");
    assert!(actions[0].text.contains("Kai"), "主大脑应包含用户自建 Kai");
    assert!(
        !actions[0].text.contains("Simon"),
        "D17：幕僚 Worker Simon 不得混入主大脑批次"
    );
    assert!(actions[0].text.contains("下一步"), "{}", actions[0].text);
}
