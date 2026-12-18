use super::*;
use gpui::{AppContext, TestAppContext};
use norma::protocol::{BrainDecision, ReportKind, ReportPriority, StaffOp, Task, Worker};

fn app_with_active_task<'a>(
    test: &'a mut TestAppContext,
    dir: &std::path::Path,
) -> (gpui::Entity<MultisoulApp>, &'a mut gpui::VisualTestContext) {
    let (entity, cx) = test.add_window_view(|_, cx| {
        MultisoulApp::new_with_pty_factory(
            cx,
            Box::new(|_, _, _, _| Err(terminal::PtyError::Io(std::io::Error::other("unused")))),
        )
    });
    entity.update(cx, |app, cx| {
        app.database_paths = storage::DatabasePaths::isolated_test(dir);
        app.enter_canvas_for_test(dir, cx);
        let (_, status) = std::sync::mpsc::channel();
        // 幕僚 token 是会话为任务 a 铸的，宿主凭它认出任务。
        let staff = brain::staff::gate::StaffTokens::default();
        staff.bind("staff-token", "a");
        staff.bind("staff-token-b", "b");
        app.install_brain_host_for_test(super::super::BrainHost {
            service: None,
            status,
            tokens: brain::staff::gate::Tokens::with_staff("main-token", staff),
        });
        let mut task = Task::new("a", "ws", "p", "Ship");
        task.workers
            .push(Worker::new("Simon", "Codex", "Build", 10, "d-1"));
        // 当前这一轮：任务里有一条正在运行的幕僚回复。
        task.begin_reply(norma::protocol::ReplyTrigger::User);
        app.staff.tasks.insert("a".into(), task);
    });
    (entity, cx)
}

fn reply(task: &str) -> BrainOp {
    BrainOp::Task {
        op: StaffOp::Phase {
            task_id: task.into(),
            phase: norma::protocol::TaskPhase::Merging,
        },
    }
}

#[test]
fn staff_roster_follows_the_active_task_and_live_workspace() {
    let mut test = TestAppContext::single();
    let dir = tempfile::tempdir().expect("isolated data");
    let (owner, cx) = app_with_active_task(&mut test, dir.path());
    let paths = storage::DatabasePaths::isolated_test(dir.path());
    let new_project = |cx: &mut gpui::Context<MultisoulApp>| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            paths.clone(),
        )
    };
    let host = cx.new(new_project);
    let peer = cx.new(new_project);
    owner.update(cx, |app, _| {
        app.desktop_host = Some(host.downgrade());
        app.workspace_route_id = Some("route-owner".into());
        let task = app.staff.tasks.get_mut("a").expect("active task");
        task.workspace_id = app.workspace_id.clone().expect("owner identity");
        task.read_desktop_id = Some("home".into());
    });
    peer.update(cx, |app, _| {
        app.workspace_id = Some("peer".into());
        app.workspace_route_id = Some("route-peer".into());
        app.runtime.set_workspace_root(dir.path().join("peer"));
    });
    host.update(cx, |app, _| {
        let desktop = &mut app.desktop_workspace;
        desktop.active_id = Some("home".into());
        for (space, name, root, session) in [
            ("home", "Alpha", dir.path().to_owned(), owner.clone()),
            ("home", "Beta", dir.path().join("peer"), peer.clone()),
            ("other", "Outside", dir.path().join("peer"), peer.clone()),
        ] {
            desktop.areas.push(storage::DesktopProjectArea {
                id: name.into(),
                desktop_workspace_id: space.into(),
                project_key: name.into(),
                root,
                display_name: name.into(),
                added_at_unix_ms: 0,
                wallpaper: None,
            });
            desktop
                .sessions
                .insert((space.into(), name.into()), session);
        }
    });
    let roster = |token, cx: &mut gpui::VisualTestContext| {
        owner.update(cx, |app, cx| {
            let norma::protocol::CardCommandResult::Brain { output } = app
                .execute_brain_command(token, BrainOp::Agents, None, cx)
                .expect("known token")
            else {
                panic!("expected brain response");
            };
            serde_json::from_str::<serde_json::Value>(&output).expect("roster JSON")
        })
    };
    let visible = roster("staff-token", cx);
    let projects = visible["projects"].as_array().expect("active staff scope");
    assert_eq!(projects.len(), 2, "外部空间的已加载项目也不能进入列表");
    assert_eq!(projects[0]["name"], "Alpha", "任务所属项目");
    assert_eq!(projects[0]["execution"], true, "只在所属项目执行");
    assert_eq!(projects[1]["name"], "Beta", "可查看同空间另一项目");
    assert_eq!(projects[1]["execution"], false, "同空间不扩大执行权限");
    for token in ["main-token", "staff-token-b"] {
        assert!(
            roster(token, cx).get("projects").is_none(),
            "主会话和非活跃任务不继承查看授权"
        );
    }
    peer.update(cx, |app, _| app.workspace_route_id = None);
    let reduced = roster("staff-token", cx);
    assert_eq!(
        reduced["projects"].as_array().unwrap().len(),
        1,
        "失效的路由立即退出范围"
    );
    host.update(cx, |app, _| {
        app.desktop_workspace.active_id = Some("other".into())
    });
    assert!(
        roster("staff-token", cx).get("projects").is_none(),
        "切换空间后旧任务不能借用新空间"
    );
}

fn report() -> BrainOp {
    BrainOp::Report {
        text: "hi".into(),
        priority: ReportPriority::Normal,
        kind: ReportKind::Status,
        reply_to: None,
        sources: vec![],
    }
}

/// 场景：宿主入口按 token 角色授权，幕僚被限制在白名单和当前这一轮的任务里。
/// 数据构造：主大脑 token 与幕僚 token；任务 a 正在进行一轮，任务 b 没有；陌生 token。
/// 预期结果：幕僚回复 a 放行、回复 b 与 decide 被拒绝并带拒绝码；主大脑 decide 放行；陌生 token 无效。
#[test]
fn host_authorizes_by_token_role_and_active_task() {
    let mut test = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let (entity, cx) = app_with_active_task(&mut test, dir.path());
    entity.update(cx, |app, _| {
        assert_eq!(
            app.authorize_brain("staff-token", &reply("a")),
            Ok(()),
            "check: app.authorize_brain('staff-token', &reply('a'))"
        );
        assert_eq!(
            app.authorize_brain("staff-token", &reply("b")),
            Err("staff.denied.other_task".into()),
            "check: app.authorize_brain('staff-token', &reply('b'))"
        );
        let decide = BrainOp::Decide {
            approval_id: "1".into(),
            decision: BrainDecision::Allow,
            reason: "ok".into(),
        };
        assert_eq!(
            app.authorize_brain("staff-token", &decide),
            Err("staff.denied.decide".into()),
            "check: app.authorize_brain('staff-token', &decide)"
        );
        assert_eq!(
            app.authorize_brain("main-token", &decide),
            Ok(()),
            "check: app.authorize_brain('main-token', &decide)"
        );
        assert_eq!(
            app.authorize_brain("worker-guess", &reply("a")),
            Err("staff.invalid_source".into()),
            "check: app.authorize_brain('worker-guess', &reply('a'))"
        );
    });
}

/// 场景：幕僚 history 在拿不到本任务那张卡时一律拒绝；主动 report 每任务 10 分钟最多 2 条。
/// 数据构造：任务 a 派过 Simon，但 Agent 名册里没有打开的卡片；幕僚读 Simon 与 Kai；连续三次 report。
/// 预期结果：两者都被拒绝（history_scope，失败即拒绝）；第三条 report 被拒绝（report_rate）。
#[test]
fn staff_history_is_task_scoped_and_reports_are_rate_limited() {
    let mut test = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let (entity, cx) = app_with_active_task(&mut test, dir.path());
    entity.update(cx, |app, _| {
        let history = |agent: &str| BrainOp::History {
            agent: agent.into(),
            last: None,
            grep: None,
        };
        assert_eq!(
            app.authorize_brain("staff-token", &history("Simon")),
            Err("staff.denied.history_scope".into()),
            "no open card for this task: fail closed"
        );
        assert_eq!(
            app.authorize_brain("staff-token", &history("Kai")),
            Err("staff.denied.history_scope".into()),
            "check: app.authorize_brain('staff-token', &history('Kai')"
        );
        assert_eq!(
            app.authorize_brain("staff-token", &report()),
            Ok(()),
            "check: app.authorize_brain('staff-token', &report())"
        );
        assert_eq!(
            app.authorize_brain("staff-token", &report()),
            Ok(()),
            "check: app.authorize_brain('staff-token', &report())"
        );
        assert_eq!(
            app.authorize_brain("staff-token", &report()),
            Err("staff.denied.report_rate".into()),
            "check: app.authorize_brain('staff-token', &report())"
        );
        assert_eq!(
            app.authorize_brain("main-token", &report()),
            Ok(()),
            "main brain is not limited"
        );
    });
}

/// 场景：幕僚自己把任务设成 done 不能紧接着归档，要等用户确认完成。
/// 数据构造：任务 a 的阶段为 Done 但不是用户手动设置；再改成用户手动设置。
/// 预期结果：前者归档被拒绝（archive_not_done），后者放行。
#[test]
fn staff_cannot_archive_a_task_it_marked_done_itself() {
    let mut test = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let (entity, cx) = app_with_active_task(&mut test, dir.path());
    entity.update(cx, |app, _| {
        let archive = BrainOp::Task {
            op: StaffOp::Archive {
                task_id: "a".into(),
                archived: true,
            },
        };
        let task = app.staff.tasks.get_mut("a").unwrap();
        task.set_phase(norma::protocol::TaskPhase::Done, false);
        assert_eq!(
            app.authorize_brain("staff-token", &archive),
            Err("staff.denied.archive_not_done".into()),
            "model-set done is not the user's confirmation"
        );
        app.staff
            .tasks
            .get_mut("a")
            .unwrap()
            .set_phase(norma::protocol::TaskPhase::Done, true);
        assert_eq!(
            app.authorize_brain("staff-token", &archive),
            Ok(()),
            "check: app.authorize_brain('staff-token', &archive)"
        );
    });
}

/// 场景：两个任务同时进行，每个幕僚会话只能操作自己的任务。
/// 数据构造：任务 a 和 b 都有正在运行的回复；a 的 token 是 staff-token，b 的是 staff-token-b；
/// 再让 b 的回复结束，只留下一个空闲的 b 会话。
/// 预期结果：a 的 token 只能操作 a，不能动 b（哪怕 b 也在跑）；b 的 token 只能操作 b；
/// b 空闲（没有进行中的回复）时它的 token 什么任务命令都不能执行。
#[test]
fn parallel_sessions_are_each_bound_to_their_own_task() {
    let mut test = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let (entity, cx) = app_with_active_task(&mut test, dir.path());
    entity.update(cx, |app, _| {
        let mut other = Task::new("b", "ws", "p", "Second");
        other.begin_reply(norma::protocol::ReplyTrigger::User);
        app.staff.tasks.insert("b".into(), other);
        assert_eq!(
            app.authorize_brain("staff-token", &reply("a")),
            Ok(()),
            "a 的会话可以操作 a"
        );
        assert_eq!(
            app.authorize_brain("staff-token", &reply("b")),
            Err("staff.denied.other_task".into()),
            "a 的会话不能动同时在跑的 b"
        );
        assert_eq!(
            app.authorize_brain("staff-token-b", &reply("b")),
            Ok(()),
            "b 的会话可以操作 b"
        );
        assert_eq!(
            app.authorize_brain("staff-token-b", &reply("a")),
            Err("staff.denied.other_task".into()),
            "b 的会话不能动 a"
        );
        if let Some(task) = app.staff.tasks.get_mut("b") {
            task.recover_interrupted();
        }
        assert_eq!(
            app.authorize_brain("staff-token-b", &reply("b")),
            Err("staff.denied.other_task".into()),
            "b 没有进行中的回复，空闲会话什么都不能做"
        );
    });
}
